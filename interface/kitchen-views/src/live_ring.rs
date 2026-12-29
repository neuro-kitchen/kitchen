//! The last seconds of a live signal, kept for drawing: samples in fixed blocks of
//! [`BLOCK_SAMPLES`], each block's per-channel minimum and maximum computed once when it closes.
//! The oldest block is dropped whole (nothing is recomputed), and any range at any zoom is drawn
//! from the block summaries (raw samples when zoomed in past one block a pixel), so no spike is
//! ever lost between pixels (min/max per column).
//!
//! Moved from dsp-kitchen `dspk` (io/live/rolling_ring.rs, `LiveRing`, 2026-12-10).

use std::collections::VecDeque;
use std::ops::Range;

/// Samples per immutable block in the rolling ring.
pub const BLOCK_SAMPLES: usize = 256;

/// One immutable time block holding raw `f32` samples (channel-major `[channels, len]`) plus its
/// precomputed per-channel `(min, max)` summary.
#[derive(Debug, Clone)]
struct RingBlock {
    first_sample: u64,
    len: usize,
    /// Channel-major `[channels * len]`.
    samples: Vec<f32>,
    /// Per-channel `(min, max)` computed once when the block closes.
    minmax: Vec<(f32, f32)>,
}

impl RingBlock {
    fn from_channel_major(first_sample: u64, channels: usize, len: usize, samples: Vec<f32>) -> Self {
        let mut minmax = Vec::with_capacity(channels);
        for c in 0..channels {
            let mut extent = Extent::default();
            for &v in &samples[c * len..(c + 1) * len] {
                extent.add(v);
            }
            minmax.push(extent.pair());
        }
        Self { first_sample, len, samples, minmax }
    }

    fn end_sample(&self) -> u64 {
        self.first_sample + self.len as u64
    }
}

/// The minimum and maximum of the values seen, NaN left out; `(NaN, NaN)` when there were none
/// (a gap, or only NaN): drawn as nothing, never as zero. Infinities are values like any other.
#[derive(Debug, Clone, Copy, Default)]
struct Extent {
    seen: bool,
    lo: f32,
    hi: f32,
}

impl Extent {
    fn add(&mut self, v: f32) {
        if v.is_nan() {
            return;
        }
        if self.seen {
            self.lo = self.lo.min(v);
            self.hi = self.hi.max(v);
        } else {
            (self.seen, self.lo, self.hi) = (true, v, v);
        }
    }

    fn merge(&mut self, (lo, hi): (f32, f32)) {
        if !lo.is_nan() {
            self.add(lo);
            self.add(hi);
        }
    }

    fn pair(self) -> (f32, f32) {
        if self.seen { (self.lo, self.hi) } else { (f32::NAN, f32::NAN) }
    }
}

/// Bounded circular block ring for the UI's ephemeral rolling window. Samples keep their place in
/// time: a gap (frames lost) stays a gap, samples already held are not taken twice.
#[derive(Debug, Clone)]
pub struct LiveRing {
    channels: usize,
    max_blocks: usize,
    blocks: VecDeque<RingBlock>,
    /// Partial block currently accumulating until it reaches `BLOCK_SAMPLES`.
    pending_first: u64,
    pending_len: usize,
    pending: Vec<Vec<f32>>,
    evicted_blocks: u64,
}

impl LiveRing {
    /// Creates a ring holding at least `capacity_samples` per channel.
    pub fn new(channels: usize, capacity_samples: usize) -> Self {
        let max_blocks = (capacity_samples / BLOCK_SAMPLES).max(2) + 1;
        Self {
            channels: channels.max(1),
            max_blocks,
            blocks: VecDeque::with_capacity(max_blocks),
            pending_first: 0,
            pending_len: 0,
            pending: (0..channels.max(1)).map(|_| Vec::with_capacity(BLOCK_SAMPLES)).collect(),
            evicted_blocks: 0,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn evicted_blocks(&self) -> u64 {
        self.evicted_blocks
    }

    /// Earliest sample still retained in the rolling ring.
    pub fn earliest_sample(&self) -> u64 {
        self.blocks.front().map_or(self.pending_first, |b| b.first_sample)
    }

    /// One past the newest sample pushed into the ring.
    pub fn head_sample(&self) -> u64 {
        if self.pending_len > 0 {
            self.pending_first + self.pending_len as u64
        } else {
            self.blocks.back().map_or(0, RingBlock::end_sample)
        }
    }

    /// Pushes channel-major `values` (`channels × samples`) starting at `first_sample`. A start
    /// after the head (frames lost) closes the block being filled, so the gap stays empty; samples
    /// before the head (already held) are skipped. When the ring exceeds `max_blocks`, the oldest
    /// block is dropped whole, nothing recomputed.
    pub fn push_f32(&mut self, first_sample: u64, samples: usize, values: &[f32]) {
        if samples == 0 || values.len() < self.channels * samples {
            return;
        }
        let started = self.pending_len > 0 || !self.blocks.is_empty();
        let head = self.head_sample();
        // Already held: keep only what is new
        let skip = if started { head.saturating_sub(first_sample).min(samples as u64) as usize } else { 0 };
        if skip == samples {
            return;
        }
        let first_sample = first_sample + skip as u64;
        if started && first_sample > head && self.pending_len > 0 {
            self.close_pending();
        }
        if self.pending_len == 0 {
            self.pending_first = first_sample;
        }

        let mut offset = skip;
        while offset < samples {
            let take = (BLOCK_SAMPLES - self.pending_len).min(samples - offset);
            for c in 0..self.channels {
                let src = &values[c * samples + offset..c * samples + offset + take];
                self.pending[c].extend_from_slice(src);
            }
            self.pending_len += take;
            offset += take;

            if self.pending_len == BLOCK_SAMPLES {
                self.close_pending();
            }
        }
    }

    /// The block being filled, closed as it is (full, or short before a gap).
    fn close_pending(&mut self) {
        let len = self.pending_len;
        let mut flat = Vec::with_capacity(self.channels * len);
        for c in 0..self.channels {
            flat.extend_from_slice(&self.pending[c]);
            self.pending[c].clear();
        }
        self.blocks.push_back(RingBlock::from_channel_major(self.pending_first, self.channels, len, flat));
        while self.blocks.len() > self.max_blocks {
            self.blocks.pop_front();
            self.evicted_blocks += 1;
        }
        self.pending_first += len as u64;
        self.pending_len = 0;
    }

    /// Computes BinMax `(min, max)` columns for `channels` over `range` at `width` screen columns.
    /// Uses precomputed immutable block summaries whenever a column spans >= 1 full block, and
    /// exact samples when zoomed in. Returns `channels.len() × width` `(min, max)` pairs;
    /// `(NaN, NaN)` where a column has no value (a gap, not yet received, only NaN).
    pub fn query_binmax(&self, channels: &[usize], range: Range<u64>, width: usize) -> Vec<(f32, f32)> {
        let width = width.max(1);
        let mut out = vec![(f32::NAN, f32::NAN); channels.len() * width];
        if range.start >= range.end || channels.is_empty() {
            return out;
        }
        let span = (range.end - range.start) as f64;
        for col in 0..width {
            let c0 = range.start + ((col as f64 / width as f64) * span).floor() as u64;
            let c1 =
                (range.start + (((col + 1) as f64 / width as f64) * span).ceil() as u64).max(c0 + 1).min(range.end);
            for (ci, &ch) in channels.iter().enumerate() {
                if ch >= self.channels {
                    continue;
                }
                let mut extent = Extent::default();
                for blk in &self.blocks {
                    if blk.end_sample() <= c0 || blk.first_sample >= c1 {
                        continue;
                    }
                    if blk.first_sample >= c0 && blk.end_sample() <= c1 {
                        // Whole block inside the column: its summary
                        extent.merge(blk.minmax[ch]);
                    } else {
                        let s0 = c0.saturating_sub(blk.first_sample) as usize;
                        let s1 = (c1 - blk.first_sample).min(blk.len as u64) as usize;
                        let row = &blk.samples[ch * blk.len..];
                        for &v in &row[s0..s1] {
                            extent.add(v);
                        }
                    }
                }
                if self.pending_len > 0 {
                    let p_end = self.pending_first + self.pending_len as u64;
                    if p_end > c0 && self.pending_first < c1 {
                        let s0 = c0.saturating_sub(self.pending_first) as usize;
                        let s1 = (c1 - self.pending_first).min(self.pending_len as u64) as usize;
                        for &v in &self.pending[ch][s0..s1] {
                            extent.add(v);
                        }
                    }
                }
                out[ci * width + col] = extent.pair();
            }
        }
        out
    }

    /// Counts the values of `channel` over `range` in `bins` equal bins of
    /// `[min_value, max_value)`, in the signal's own unit: the blocks held and the one being
    /// filled. Values outside the range, and NaN, are not counted.
    pub fn amplitude_histogram(
        &self,
        channel: usize,
        range: Range<u64>,
        bins: usize,
        min_value: f32,
        max_value: f32,
    ) -> Vec<u32> {
        let bins = bins.max(1);
        let mut counts = vec![0u32; bins];
        if channel >= self.channels
            || range.start >= range.end
            || min_value.is_nan()
            || max_value.is_nan()
            || max_value <= min_value
        {
            return counts;
        }
        let width = f64::from(max_value) - f64::from(min_value);
        let mut count = |values: &[f32]| {
            for &v in values {
                // NaN fails both comparisons
                if !(v >= min_value && v < max_value) {
                    continue;
                }
                let idx = ((f64::from(v) - f64::from(min_value)) / width * bins as f64) as usize;
                counts[idx.min(bins - 1)] += 1;
            }
        };
        for blk in &self.blocks {
            if blk.end_sample() <= range.start || blk.first_sample >= range.end {
                continue;
            }
            let s0 = range.start.saturating_sub(blk.first_sample) as usize;
            let s1 = (range.end - blk.first_sample).min(blk.len as u64) as usize;
            count(&blk.samples[channel * blk.len..][s0..s1]);
        }
        let p_end = self.pending_first + self.pending_len as u64;
        if self.pending_len > 0 && p_end > range.start && self.pending_first < range.end {
            let s0 = range.start.saturating_sub(self.pending_first) as usize;
            let s1 = (range.end - self.pending_first).min(self.pending_len as u64) as usize;
            count(&self.pending[channel][s0..s1]);
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest_blocks_and_keeps_spike_extrema() {
        let mut ring = LiveRing::new(2, BLOCK_SAMPLES * 4);
        // 10 blocks; the ring keeps the last 5
        for b in 0..10u64 {
            let mut vals = vec![1.0f32; 2 * BLOCK_SAMPLES];
            if b == 8 {
                vals[42] = -95.0;
                vals[43] = 45.0;
            }
            ring.push_f32(b * BLOCK_SAMPLES as u64, BLOCK_SAMPLES, &vals);
        }
        assert_eq!(ring.evicted_blocks(), 5);
        let head = ring.head_sample();
        assert_eq!(head, 10 * BLOCK_SAMPLES as u64);
        let cols = ring.query_binmax(&[0], ring.earliest_sample()..head, 16);
        let min_all = cols.iter().map(|(lo, _)| *lo).fold(f32::INFINITY, f32::min);
        let max_all = cols.iter().map(|(_, hi)| *hi).fold(f32::NEG_INFINITY, f32::max);
        assert_eq!((min_all, max_all), (-95.0, 45.0), "no spike lost between pixels");
        let hist = ring.amplitude_histogram(0, ring.earliest_sample()..head, 20, -100.0, 100.0);
        assert_eq!(hist.iter().sum::<u32>(), 5 * BLOCK_SAMPLES as u32, "every value held, once");
    }

    #[test]
    fn a_gap_stays_a_gap_and_later_samples_keep_their_place() {
        let mut ring = LiveRing::new(1, BLOCK_SAMPLES * 8);
        ring.push_f32(0, 100, &[1.0; 100]);
        // Samples 100..300 lost; the next frame starts at 300 with a spike at 300
        let mut later = vec![2.0; 100];
        later[0] = 50.0;
        ring.push_f32(300, 100, &later);
        assert_eq!(ring.head_sample(), 400);
        // One column per sample
        let cols = ring.query_binmax(&[0], 0..400, 400);
        assert_eq!(cols[99], (1.0, 1.0));
        assert!(cols[100..300].iter().all(|(lo, hi)| lo.is_nan() && hi.is_nan()), "the gap is empty, not zero");
        assert_eq!(cols[300], (50.0, 50.0), "the spike at its own sample");
        assert_eq!(cols[301], (2.0, 2.0));
    }

    #[test]
    fn samples_held_already_are_not_taken_twice() {
        let mut ring = LiveRing::new(1, BLOCK_SAMPLES * 8);
        ring.push_f32(0, 100, &(0..100).map(|i| i as f32).collect::<Vec<_>>());
        ring.push_f32(50, 100, &(50..150).map(|i| -(i as f32)).collect::<Vec<_>>());
        assert_eq!(ring.head_sample(), 150);
        let cols = ring.query_binmax(&[0], 0..150, 150);
        assert_eq!(cols[60], (60.0, 60.0), "the first copy stays");
        assert_eq!(cols[120], (-120.0, -120.0), "the new part is added");
        ring.push_f32(0, 10, &[9.0; 10]);
        assert_eq!(ring.head_sample(), 150, "wholly old: ignored");
        let hist = ring.amplitude_histogram(0, 0..150, 300, -150.0, 150.0);
        assert_eq!(hist.iter().sum::<u32>(), 150);
    }

    #[test]
    fn nan_and_infinities_are_reported_as_they_are() {
        let mut ring = LiveRing::new(1, BLOCK_SAMPLES * 4);
        let mut vals = vec![f32::NAN; BLOCK_SAMPLES];
        vals[10] = f32::NEG_INFINITY;
        vals[11] = 3.0;
        ring.push_f32(0, BLOCK_SAMPLES, &vals);
        ring.push_f32(BLOCK_SAMPLES as u64, BLOCK_SAMPLES, &vec![f32::NAN; BLOCK_SAMPLES]);
        let whole = ring.query_binmax(&[0], 0..BLOCK_SAMPLES as u64, 1);
        assert_eq!(whole, [(f32::NEG_INFINITY, 3.0)], "−∞ is a value, NaN is left out");
        let empty = ring.query_binmax(&[0], BLOCK_SAMPLES as u64..2 * BLOCK_SAMPLES as u64, 1);
        assert!(empty[0].0.is_nan(), "only NaN: no value, not zero");
        let hist = ring.amplitude_histogram(0, 0..2 * BLOCK_SAMPLES as u64, 4, 0.0, 4.0);
        assert_eq!(hist, [0, 0, 0, 1], "NaN and −∞ are not counted; 3.0 in [3, 4)");
    }
}
