//! Filling a pyramid: pages built from blocks of samples (or from buckets computed elsewhere),
//! finer levels merged inside a page, coarser levels merged by the last page that completes them.

use std::sync::atomic::Ordering;

use super::{DONE, MERGING, Pyramid};
use crate::error::{StoreError, StoreResult};
use crate::lod::envelope::fold::{Block, Columns, EMPTY, fold_block, merge};
use crate::lod::read::read_pipelined;
use crate::source::DenseSource;

impl Pyramid {
    /// Merges bucket `bucket` of `level` from its children one level finer.
    pub(super) fn merge_children(&self, level: usize, bucket: u64, children_end: u64) {
        for ch in 0..self.layout.channels {
            let a = self.get(level - 1, ch, 2 * bucket);
            let v = if 2 * bucket + 1 < children_end { merge(a, self.get(level - 1, ch, 2 * bucket + 1)) } else { a };
            self.set(level, ch, bucket, v);
        }
    }

    /// Builds page `page` from `block` (which holds its samples), unless another thread took it.
    pub(super) fn build_page(&self, block: &Block, page: u64, scratch: &mut Vec<[f32; 2]>) {
        let (word, bit) = ((page / 64) as usize, 1u64 << (page % 64));
        if self.claimed[word].fetch_or(bit, Ordering::AcqRel) & bit != 0 {
            return;
        }
        let l = &self.layout;
        let range = l.page_range(page);
        let first = l.buckets_of(0, &range);
        let count = (first.end - first.start) as usize;
        scratch.clear();
        scratch.resize(l.channels * count, EMPTY);
        let offset = (range.start - block.first) as usize;
        let columns = Columns::Buckets { origin: range.start, size: l.base, count };
        fold_block(block, offset..offset + (range.end - range.start) as usize, columns, scratch);
        self.publish_page(page, scratch, count);
    }

    /// Writes page `page`'s level-0 buckets (`rows`: `count` per channel, channel after channel),
    /// merges its finer levels and the coarser buckets it completes, and marks it built. The
    /// caller claimed the page.
    pub(super) fn publish_page(&self, page: u64, rows: &[[f32; 2]], count: usize) {
        let (word, bit) = ((page / 64) as usize, 1u64 << (page % 64));
        let l = &self.layout;
        let range = l.page_range(page);
        let first = l.buckets_of(0, &range);
        for (ch, row) in rows.chunks_exact(count).take(l.channels).enumerate() {
            // SAFETY: level-0 buckets of this page are contiguous per channel and owned by us.
            unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), self.slot(0, ch, first.start), count) };
        }
        for k in 1..=l.page_level {
            let children_end = l.buckets_of(k - 1, &range).end;
            for j in l.buckets_of(k, &range) {
                self.merge_children(k, j, children_end);
            }
        }
        self.ready[word].fetch_or(bit, Ordering::Release);
        {
            let _g = self.bitmap_lock.lock().unwrap_or_else(|e| e.into_inner());
            let current = self.ready[word].load(Ordering::Acquire);
            self.storage.write_ready_word(word, current);
        }

        // Coarser levels: the last child of a bucket merges it, then reports to its parent
        let mut child = page;
        for k in l.page_level + 1..l.levels.len() {
            let j = child / 2;
            let state = &self.upper[k - l.page_level - 1][j as usize];
            if state.fetch_sub(1, Ordering::AcqRel) != MERGING + 1 {
                return;
            }
            self.merge_children(k, j, l.levels[k - 1].buckets);
            state.store(DONE, Ordering::Release);
            child = j;
        }
    }

    /// Builds the pages holding samples `start..end` that are not built yet, reading every
    /// channel in the source's native order, consecutive pages together (up to `block_values`
    /// values per read, at least one page), reading ahead while pages are built. Returns
    /// `Ok(false)` when `stop` returned true before a read; pages built until then are kept. A
    /// file is marked complete once every page is built.
    pub fn fill(
        &self,
        source: &dyn DenseSource,
        start: u64,
        end: u64,
        block_values: usize,
        stop: impl Fn() -> bool + Sync,
    ) -> StoreResult<bool> {
        let info = source.shape();
        if info.channels != self.layout.channels || info.samples != self.layout.samples {
            return Err(StoreError::InvalidConfig("source does not match the min/max pyramid shape".into()));
        }
        let pages = self.pages_of(start, end);
        if self.layout.channels == 0 || pages.is_empty() {
            return Ok(true);
        }
        let page_values = self.layout.channels * self.layout.page_samples as usize;
        let per_read = (block_values / page_values).max(1) as u64;
        let taken = |p: u64| self.claimed[(p / 64) as usize].load(Ordering::Acquire) & (1 << (p % 64)) != 0;
        let mut ranges = Vec::new();
        let mut p = pages.start;
        while p < pages.end {
            if taken(p) {
                p += 1;
                continue;
            }
            let mut q = p + 1;
            while q < pages.end && q - p < per_read && !taken(q) {
                q += 1;
            }
            ranges.push(self.layout.page_range(p).start..self.layout.page_range(q - 1).end);
            p = q;
        }
        let mut scratch = Vec::new();
        let done = read_pipelined(source, ranges, stop, |block| {
            let end = block.first + block.samples as u64;
            for page in self.pages_of(block.first, end) {
                self.build_page(block, page, &mut scratch);
            }
        })?;
        if self.is_complete() && !self.marked_complete.swap(true, Ordering::AcqRel) {
            self.storage.mark_complete()?;
        }
        Ok(done)
    }

    /// Level-0 buckets ([`Self::base`] samples each) of page `page`.
    pub fn page_buckets(&self, page: u64) -> usize {
        let range = self.layout.page_range(page);
        let b = self.layout.buckets_of(0, &range);
        (b.end - b.start) as usize
    }

    /// Builds page `page` from its level-0 `[min, max]` buckets, computed elsewhere (a browser
    /// page decodes chunks on several workers and sends only these): `rows` holds
    /// [`Self::page_buckets`] per channel, channel after channel, [`EMPTY`] (`[+∞, −∞]`)
    /// for buckets without samples. Returns `false` when the page was built or taken already, or `rows` has the wrong
    /// length. Fills the same buckets as [`Self::fill`] given the same samples.
    pub fn build_page_from_buckets(&self, page: u64, rows: &[[f32; 2]]) -> StoreResult<bool> {
        if page >= self.layout.pages {
            return Ok(false);
        }
        let count = self.page_buckets(page);
        if rows.len() != count * self.layout.channels {
            return Err(StoreError::ShapeMismatch {
                expected: vec![self.layout.channels, count],
                actual: vec![rows.len()],
            });
        }
        let (word, bit) = ((page / 64) as usize, 1u64 << (page % 64));
        if self.claimed[word].fetch_or(bit, Ordering::AcqRel) & bit != 0 {
            return Ok(false);
        }
        self.publish_page(page, rows, count);
        if self.is_complete() && !self.marked_complete.swap(true, Ordering::AcqRel) {
            self.storage.mark_complete()?;
        }
        Ok(true)
    }

    /// The whole pyramid as bytes, once complete (to keep it: a browser page stores its
    /// in-memory pyramid so the recording opens complete next time); `None` before.
    pub fn complete_bytes(&self) -> Option<Vec<u8>> {
        if !self.is_complete() {
            return None;
        }
        // SAFETY: every bucket is built, and built buckets are never written again.
        Some(unsafe { std::slice::from_raw_parts(self.storage.ptr(), self.layout.bytes) }.to_vec())
    }

    /// Fills this (still empty) pyramid from `bytes` that [`Self::complete_bytes`] gave for the
    /// same recording and base, and marks it complete. Returns `false`, changing nothing, when
    /// the length does not match or a page was taken already.
    pub fn restore(&self, bytes: &[u8]) -> bool {
        if bytes.len() != self.layout.bytes
            || (0..self.layout.pages)
                .any(|p| self.claimed[(p / 64) as usize].load(Ordering::Acquire) & (1 << (p % 64)) != 0)
        {
            return false;
        }
        for w in &self.claimed {
            w.store(u64::MAX, Ordering::Release);
        }
        // SAFETY: no page was claimed, so no thread writes or reads a bucket of it; readers only
        // read buckets after their ready bit (set below, `Release`).
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.storage.ptr(), bytes.len()) };
        let n = self.layout.pages;
        for (w, word) in self.ready.iter().enumerate() {
            let valid = (n - 64 * w as u64).min(64);
            word.store(if valid == 64 { u64::MAX } else { (1 << valid) - 1 }, Ordering::Release);
        }
        for level in &self.upper {
            for state in level {
                state.store(DONE, Ordering::Release);
            }
        }
        self.marked_complete.store(true, Ordering::Release);
        true
    }
}
