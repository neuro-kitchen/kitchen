//! Fitting the line: pulses paired by their intervals, least squares, outliers dropped, refitted.

use super::{Alignment, SyncError};

/// The map from `source` pulse times to `reference` pulse times (both sorted, seconds).
pub fn fit(source: &[f64], reference: &[f64]) -> Result<Alignment, SyncError> {
    if source.len() < 2 || reference.len() < 2 {
        return Err(SyncError::TooFewPulses { source: source.len(), reference: reference.len() });
    }
    let (shift, ambiguous) = interval_shift(source, reference);
    // A first line from the pulses paired by the shift whose intervals agree (a pulse lost on
    // one side shifts the pairs after it: those intervals disagree and are left out)
    let paired = |i: usize| {
        let j = i as isize + shift;
        (j >= 0 && (j as usize) < reference.len()).then_some(j as usize)
    };
    let mut pairs = Vec::new();
    for i in 0..source.len() - 1 {
        let (Some(j), Some(k)) = (paired(i), paired(i + 1)) else { continue };
        let (da, db) = (source[i + 1] - source[i], reference[k] - reference[j]);
        if (da - db).abs() <= (0.01 * db.abs()).max(1e-3) {
            pairs.push((source[i], reference[j]));
            pairs.push((source[i + 1], reference[k]));
        }
    }
    pairs.dedup();
    let first = least_squares(&pairs).ok_or(SyncError::NoMatch)?;
    // Paired again by nearness on that line (lost pulses drop out), outliers dropped, refitted
    let tolerance = 0.25 * median_interval(reference);
    let near = pair_near(source, reference, &first, tolerance);
    if near.len() < 2 {
        return Err(SyncError::NoMatch);
    }
    let line = least_squares(&near).ok_or(SyncError::NoMatch)?;
    let kept = drop_outliers(&near, &line);
    let line = least_squares(&kept).unwrap_or(line);
    let residuals: Vec<f64> = kept.iter().map(|&(s, r)| (line.0 * s + line.1 - r).abs()).collect();
    let rms = (residuals.iter().map(|r| r * r).sum::<f64>() / residuals.len() as f64).sqrt();
    let max = residuals.iter().copied().fold(0.0, f64::max);
    Ok(Alignment { slope: line.0, offset: line.1, pulses: kept.len(), rms, max, ambiguous })
}

/// The index shift `k` pairing `source[i]` with `reference[i + k]` whose intervals agree best,
/// and whether the intervals were too regular to tell (then `k` pairs the first pulses).
fn interval_shift(source: &[f64], reference: &[f64]) -> (isize, bool) {
    let a: Vec<f64> = source.windows(2).map(|w| w[1] - w[0]).collect();
    let b: Vec<f64> = reference.windows(2).map(|w| w[1] - w[0]).collect();
    let regular = |v: &[f64]| {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        sd < 0.01 * mean.abs()
    };
    if a.len() < 3 || b.len() < 3 || (regular(&a) && regular(&b)) {
        return (0, true);
    }
    let min_overlap = a.len().min(b.len()).min(5).max(2);
    // The best agreement; among equal ones (a repeating pattern) the longest overlap
    let mut best = (0isize, f64::INFINITY, 0usize);
    for k in -(a.len() as isize - 1)..(b.len() as isize) {
        let (mut sum, mut n) = (0.0, 0usize);
        for (i, x) in a.iter().enumerate() {
            let j = i as isize + k;
            if j >= 0 && (j as usize) < b.len() {
                sum += (x - b[j as usize]).abs();
                n += 1;
            }
        }
        if n < min_overlap {
            continue;
        }
        let score = sum / n as f64;
        if score < best.1 - 1e-6 || (score <= best.1 + 1e-6 && n > best.2) {
            best = (k, score, n);
        }
    }
    (best.0, false)
}

/// For each source pulse, the reference pulse nearest where the line puts it, within `tolerance`.
fn pair_near(source: &[f64], reference: &[f64], line: &(f64, f64), tolerance: f64) -> Vec<(f64, f64)> {
    source
        .iter()
        .filter_map(|&s| {
            let t = line.0 * s + line.1;
            let i = reference.partition_point(|&r| r < t);
            let candidates = [i.checked_sub(1), Some(i)];
            let nearest = candidates
                .into_iter()
                .flatten()
                .filter_map(|j| reference.get(j))
                .min_by(|x, y| (*x - t).abs().total_cmp(&(*y - t).abs()))?;
            ((nearest - t).abs() <= tolerance).then_some((s, *nearest))
        })
        .collect()
}

/// The pairs within 5 median absolute deviations of the line (all of them when that leaves
/// fewer than 2).
fn drop_outliers(pairs: &[(f64, f64)], line: &(f64, f64)) -> Vec<(f64, f64)> {
    let mut res: Vec<f64> = pairs.iter().map(|&(s, r)| (line.0 * s + line.1 - r).abs()).collect();
    res.sort_by(f64::total_cmp);
    let mad = res[res.len() / 2].max(1e-9);
    let kept: Vec<(f64, f64)> =
        pairs.iter().copied().filter(|&(s, r)| (line.0 * s + line.1 - r).abs() <= 5.0 * mad).collect();
    if kept.len() >= 2 { kept } else { pairs.to_vec() }
}

/// Slope and offset of `r = slope · s + offset`, least squares (centred, for precision with
/// large times).
fn least_squares(pairs: &[(f64, f64)]) -> Option<(f64, f64)> {
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f64;
    let ms = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let mr = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = pairs.iter().map(|p| (p.0 - ms).powi(2)).sum();
    if sxx <= 0.0 {
        return None;
    }
    let sxy: f64 = pairs.iter().map(|p| (p.0 - ms) * (p.1 - mr)).sum();
    let slope = sxy / sxx;
    Some((slope, mr - slope * ms))
}

fn median_interval(t: &[f64]) -> f64 {
    let mut d: Vec<f64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    d.sort_by(f64::total_cmp);
    d[d.len() / 2]
}
