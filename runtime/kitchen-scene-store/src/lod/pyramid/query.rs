//! Reading a pyramid: envelopes at any zoom from the coarsest level with at most one bucket per
//! column, and what is built so far.

use super::Pyramid;
use crate::error::{StoreError, StoreResult};
use crate::lod::envelope::fold::{EMPTY, finish, merge};

impl Pyramid {
    /// `[min, max]` per pixel column of samples `start..end` for each of `channels`, written
    /// row by row into `out` (`channels.len() × width`). Columns not built yet, or holding only
    /// NaN samples, are NaN. Returns `false` (leaving `out` untouched) when a column spans fewer
    /// than `base` samples: read those windows from the recording.
    pub fn envelope(
        &self,
        channels: &[usize],
        start: u64,
        end: u64,
        width: usize,
        out: &mut [[f32; 2]],
    ) -> StoreResult<bool> {
        self.envelope_inner(channels, start, end, width, false, out)
    }

    /// Like [`Self::envelope`], but falls back to level 0 when a column spans fewer than `base`
    /// samples (so zoomed-out views wider than the GPU tile budget never hit a blank dead zone on
    /// high-channel recordings or 4K displays).
    pub fn envelope_clamped(
        &self,
        channels: &[usize],
        start: u64,
        end: u64,
        width: usize,
        out: &mut [[f32; 2]],
    ) -> StoreResult<()> {
        self.envelope_inner(channels, start, end, width, true, out).map(|_| ())
    }

    pub(super) fn envelope_inner(
        &self,
        channels: &[usize],
        start: u64,
        end: u64,
        width: usize,
        clamp: bool,
        out: &mut [[f32; 2]],
    ) -> StoreResult<bool> {
        let l = &self.layout;
        if let Some(&channel) = channels.iter().find(|&&c| c >= l.channels) {
            return Err(StoreError::InvalidChannel { channel, total: l.channels });
        }
        if start >= end || end > l.samples || width == 0 {
            return Err(StoreError::SampleRange { start, end, total: l.samples });
        }
        if out.len() != channels.len() * width {
            return Err(StoreError::ShapeMismatch { expected: vec![channels.len(), width], actual: vec![out.len()] });
        }
        let n = end - start;
        let k = match l.view_level(n, width) {
            Some(k) => k,
            None if clamp => 0,
            None => return Ok(false),
        };
        let bucket = l.levels[k].bucket;
        let max_buckets = l.levels[k].buckets;
        let edge = |x: usize| (start + x as u64 * n / width as u64) / bucket;
        for x in 0..width {
            let mut j0 = edge(x);
            let mut j1 = if x + 1 == width { end.div_ceil(bucket) } else { edge(x + 1) };
            if clamp {
                j0 = j0.min(max_buckets.saturating_sub(1));
                j1 = j1.max(j0 + 1).min(max_buckets);
            }
            let built = (j0..j1).all(|j| self.bucket_ready(k, j));
            for (r, &ch) in channels.iter().enumerate() {
                out[r * width + x] =
                    if built { (j0..j1).fold(EMPTY, |acc, j| merge(acc, self.get(k, ch, j))) } else { EMPTY };
            }
        }
        finish(out);
        Ok(true)
    }

    /// Sample range column `x` of a `width`-column envelope of `start..end` covers (the
    /// bucket-aligned edges [`envelope`](Self::envelope) uses), or `None` for raw windows.
    pub fn column_samples(&self, start: u64, end: u64, width: usize, x: usize) -> Option<(u64, u64)> {
        let n = end.checked_sub(start)?;
        let bucket = self.layout.levels[self.layout.view_level(n, width)?].bucket;
        let edge = |x: usize| (start + x as u64 * n / width as u64) / bucket;
        let j1 = if x + 1 == width { end.div_ceil(bucket) } else { edge(x + 1) };
        Some((edge(x) * bucket, (j1 * bucket).min(self.layout.samples)))
    }

    /// Pages in all (the unit of filling, [`Self::page_samples`] each, the last one shorter).
    pub fn pages(&self) -> u64 {
        self.layout.pages
    }

    /// Whether page `page` is built.
    pub fn page_built(&self, page: u64) -> bool {
        page < self.layout.pages && self.page_ready(page)
    }

    /// Sample range `start..end` covered by page `page`.
    pub fn page_range(&self, page: u64) -> std::ops::Range<u64> {
        self.layout.page_range(page)
    }

    /// Total samples across all ready pages (equals [`Self::samples`] once complete).
    pub fn done_samples(&self) -> u64 {
        (0..self.layout.pages)
            .filter(|&p| self.page_ready(p))
            .map(|p| {
                let r = self.layout.page_range(p);
                r.end - r.start
            })
            .sum()
    }

    /// Whether each of `columns` equal parts of the recording is built (every page in it): a
    /// map of the overview for a progress bar.
    pub fn built_columns(&self, columns: usize) -> Vec<bool> {
        let total = self.layout.samples;
        (0..columns)
            .map(|x| {
                let (a, b) = (total * x as u64 / columns as u64, total * (x as u64 + 1) / columns as u64);
                self.covers(a, b.max(a + 1))
            })
            .collect()
    }
}
