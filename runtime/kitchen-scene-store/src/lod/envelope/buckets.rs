use super::fold::{EMPTY, fold};

/// Fast min-max envelope decimation for real-time visualization.
/// For each bucket of samples, emits `[min, max]` to preserve high-frequency spike peaks.
pub fn min_max_decimate(input_samples: &[f32], target_buckets: usize) -> Vec<f32> {
    if input_samples.is_empty() || target_buckets == 0 {
        return Vec::new();
    }

    if input_samples.len() <= target_buckets * 2 {
        return input_samples.to_vec();
    }

    let mut output = Vec::with_capacity(target_buckets * 2);
    let bucket_size = input_samples.len() as f64 / target_buckets as f64;

    for i in 0..target_buckets {
        let start = (i as f64 * bucket_size).floor() as usize;
        let end = (((i + 1) as f64 * bucket_size).ceil() as usize).min(input_samples.len());

        let [min_val, max_val] = fold(&input_samples[start..end], EMPTY);
        output.push(min_val);
        output.push(max_val);
    }

    output
}

/// Allocation-free min-max decimation into a caller-owned buffer of `[min, max]` pairs.
///
/// Unlike [`min_max_decimate`], every output bucket is always a `[min, max]` pair, even when
/// there are fewer input samples than buckets (neighbouring buckets then repeat a sample), so
/// renderers can map bucket `i` to screen column `i` without special cases.
/// An empty input fills `output` with `[0.0, 0.0]`.
pub fn min_max_decimate_into(input_samples: &[f32], output: &mut [[f32; 2]]) {
    let n = input_samples.len();
    let buckets = output.len();
    if n == 0 {
        output.fill([0.0, 0.0]);
        return;
    }

    for (i, bucket) in output.iter_mut().enumerate() {
        let start = ((i as u64 * n as u64) / buckets as u64) as usize;
        let end = ((((i + 1) as u64 * n as u64) / buckets as u64) as usize).max(start + 1).min(n);
        let start = start.min(n - 1);
        *bucket = fold(&input_samples[start..end], EMPTY);
    }
}
