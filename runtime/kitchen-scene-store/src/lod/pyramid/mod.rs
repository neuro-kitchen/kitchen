//! Min/max pyramids of a whole recording: exact envelopes at any zoom without reading every
//! sample.
//!
//! One [`Pyramid`] serves every case. It is kept either in memory, for one session (base
//! [`MEMORY_BASE`]), or in a file next to the recording, built once and reused (base
//! [`FILE_BASE`]). It is filled page by page (about a second each) in any order: wherever a view
//! looks ([`Pyramid::fill`]), or in the background nearest the view first ([`PyramidBuilder`]).
//! Several threads may fill and read one pyramid at once; each page is built once.
//!
//! An envelope uses the coarsest level with at most one bucket per pixel column, with column
//! edges aligned to its buckets: every sample falls into exactly one column, so no peak is lost
//! (column edges move by less than one column). Columns finer than `base` samples are read raw.
//!
//! Files: `layout.rs` (bucket and page geometry), `storage.rs` (memory or file bytes),
//! `paths.rs` (a file's identity and where it is kept), `build.rs` (filling pages and merging
//! levels), `query.rs` (envelopes and what is built), `builder.rs` (the background filler).
//! Moved from dsp-kitchen's `dspk::view::pyramid` (2026-12-07); the file format is unchanged, so
//! pyramids dsp-kitchen built open here.

mod build;
pub mod builder;
pub mod layout;
mod paths;
mod query;
mod storage;

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use crate::error::{StoreError, StoreResult};
use crate::source::DenseSource;

use layout::Layout;
use storage::{Storage, data_offset};

pub use builder::{OnProgress, Progress, PyramidBuilder};
pub use layout::PAGE_SEC;
pub use paths::{PyramidIdentity, cache_dir, drv_pyramid_path, new_uuid, pyramid_path, recording_uuid};

/// Level-0 bucket (samples) of an in-memory pyramid. The pyramid holds about `4 / base` floats
/// per sample, so 256 costs 1/64 of the recording as f32 (filled regions only).
pub const MEMORY_BASE: u64 = 256;
/// Level-0 bucket (samples) of a file pyramid: finer than [`MEMORY_BASE`] (zooms closer before
/// raw reads take over) at 1/16 of the recording as f32, on disk.
pub const FILE_BASE: u64 = 64;

/// State of a bucket coarser than a page: children still to come (1 or 2), then `MERGING`
/// while the last child's thread merges them, then `DONE`.
const MERGING: u8 = 0;
const DONE: u8 = u8::MAX;

/// A min/max pyramid of one recording, in memory or in a file.
pub struct Pyramid {
    storage: Storage,
    layout: Layout,
    /// One bit per page: taken by the thread building it.
    claimed: Vec<AtomicU64>,
    /// One bit per page: built (published with `Release`).
    ready: Vec<AtomicU64>,
    /// Serializes writing a ready word into the mmapped bitmap so concurrent pages in the same
    /// 64-page word never clobber each other's bit.
    bitmap_lock: Mutex<()>,
    /// Per level above `layout.page_level`, the state of each bucket.
    upper: Vec<Vec<AtomicU8>>,
    marked_complete: AtomicBool,
}

// SAFETY: page buckets are written only by the thread that claimed the page, before its ready
// bit is set (`Release`); a coarser bucket only by the thread that took it to `MERGING`, before
// `DONE` (`Release`). Readers only read buckets whose bit or state they saw (`Acquire`).
unsafe impl Send for Pyramid {}
unsafe impl Sync for Pyramid {}

fn bits(n: u64) -> Vec<AtomicU64> {
    (0..n.div_ceil(64)).map(|_| AtomicU64::new(0)).collect()
}

impl Pyramid {
    pub(super) fn file_layout(channels: usize, samples: u64, sample_rate_hz: f64, base: u64) -> Layout {
        let pages = Layout::new(channels, samples, sample_rate_hz, base, 0).pages;
        Layout::new(channels, samples, sample_rate_hz, base, data_offset(pages))
    }

    pub(super) fn with_storage(storage: Storage, layout: Layout, ready_words: Option<&[u64]>, complete: bool) -> Self {
        let make_bits = |n: u64| -> Vec<AtomicU64> {
            let words = n.div_ceil(64) as usize;
            if complete {
                return (0..words)
                    .map(|w| {
                        let valid = (n - 64 * w as u64).min(64);
                        AtomicU64::new(if valid == 64 { u64::MAX } else { (1 << valid) - 1 })
                    })
                    .collect();
            }
            if let Some(saved) = ready_words {
                return (0..words)
                    .map(|w| {
                        let valid = (n - 64 * w as u64).min(64);
                        let mask = if valid == 64 { u64::MAX } else { (1 << valid) - 1 };
                        AtomicU64::new(saved.get(w).copied().unwrap_or(0) & mask)
                    })
                    .collect();
            }
            bits(n)
        };
        let upper = (layout.page_level + 1..layout.levels.len())
            .map(|k| {
                let below = layout.levels[k - 1].buckets;
                (0..layout.levels[k].buckets)
                    .map(|j| {
                        AtomicU8::new(if complete {
                            DONE
                        } else if 2 * j + 1 < below {
                            2
                        } else {
                            1
                        })
                    })
                    .collect()
            })
            .collect();
        let p = Self {
            claimed: make_bits(layout.pages),
            ready: make_bits(layout.pages),
            bitmap_lock: Mutex::new(()),
            upper,
            marked_complete: AtomicBool::new(complete),
            storage,
            layout,
        };
        // Reconstruct coarser levels for a resumed partial file from the persisted ready pages
        if !complete && ready_words.is_some() {
            for k in p.layout.page_level + 1..p.layout.levels.len() {
                let below = p.layout.levels[k - 1].buckets;
                for j in 0..p.layout.levels[k].buckets {
                    let left_ready = p.bucket_ready(k - 1, 2 * j);
                    let has_right = 2 * j + 1 < below;
                    let right_ready = !has_right || p.bucket_ready(k - 1, 2 * j + 1);
                    if left_ready && right_ready {
                        p.merge_children(k, j, below);
                        p.upper[k - p.layout.page_level - 1][j as usize].store(DONE, Ordering::Release);
                    } else {
                        let remaining = (!left_ready as u8) + (has_right && !right_ready) as u8;
                        p.upper[k - p.layout.page_level - 1][j as usize].store(remaining, Ordering::Release);
                    }
                }
            }
            if p.is_complete() && !p.marked_complete.swap(true, Ordering::AcqRel) {
                let _ = p.storage.mark_complete();
            }
        }
        p
    }

    /// An empty pyramid of `source` in memory, with level-0 buckets of `base` samples
    /// ([`MEMORY_BASE`] unless there is a reason otherwise).
    pub fn in_memory(source: &dyn DenseSource, base: u64) -> StoreResult<Self> {
        check_base(base)?;
        let info = source.shape();
        let layout = Layout::new(info.channels, info.samples, info.rate, base, 0);
        Ok(Self::with_storage(Storage::memory(layout.bytes)?, layout, None, false))
    }

    /// An empty pyramid with the given shape in memory (e.g. a derived chain whose channel count
    /// differs from the raw recording's).
    pub fn in_memory_shape(channels: usize, samples: u64, sample_rate_hz: f64, base: u64) -> StoreResult<Self> {
        check_base(base)?;
        let layout = Layout::new(channels, samples, sample_rate_hz, base, 0);
        Ok(Self::with_storage(Storage::memory(layout.bytes)?, layout, None, false))
    }

    /// Opens an existing pyramid file at `path` built from `identity` with level-0 bucket `base`
    /// (complete or partial — partial files resume from their persisted ready-page bitmap);
    /// `None` when it is missing or built from a different recording, base, or chain signature.
    pub fn open_file(path: &Path, identity: &PyramidIdentity, base: u64) -> StoreResult<Option<Self>> {
        check_base(base)?;
        let layout = Self::file_layout(identity.channels, identity.samples, identity.sample_rate_hz, base);
        let words = layout.pages.div_ceil(64) as usize;
        Ok(Storage::open_file(path, identity, base, layout.bytes, words)?.map(|(s, ready, complete)| {
            Self::with_storage(s, layout, if complete { None } else { Some(&ready) }, complete)
        }))
    }

    /// A new, empty pyramid file at `path` (replacing any other in place) to fill.
    pub fn create_file(path: &Path, identity: &PyramidIdentity, base: u64) -> StoreResult<Self> {
        check_base(base)?;
        let layout = Self::file_layout(identity.channels, identity.samples, identity.sample_rate_hz, base);
        let words = layout.pages.div_ceil(64) as usize;
        Ok(Self::with_storage(Storage::create_file(path, identity, base, layout.bytes, words)?, layout, None, false))
    }

    /// Opens or creates/resets the derived-chain pyramid at
    /// `<dir>/cache/<file name>.cache/drv/<drv_id>_drv_<source_id>.minmax` for `identity` (which
    /// carries the chain's signature). Resumes if the file matches `identity`; resets in place if
    /// the chain changed; falls back to memory if the folder cannot be written.
    pub fn open_or_create_drv(
        path: &Path,
        source_id: &str,
        drv_id: &str,
        identity: &PyramidIdentity,
        base: u64,
    ) -> StoreResult<Self> {
        let file = drv_pyramid_path(path, source_id, drv_id);
        if let Some(pyramid) = Self::open_file(&file, identity, base)? {
            return Ok(pyramid);
        }
        match Self::create_file(&file, identity, base) {
            Ok(pyramid) => Ok(pyramid),
            Err(e) => {
                tracing::warn!("cannot write {}: {e}; keeping the derived min/max pyramid in memory", file.display());
                Self::in_memory_shape(identity.channels, identity.samples, identity.sample_rate_hz, base)
            }
        }
    }

    /// The pyramid of source `source_id` of the recording at `path`, base [`FILE_BASE`]: the
    /// existing file next to it (complete or resumable), else a new file there, else (no path, or
    /// a folder that cannot be written) one in memory at [`MEMORY_BASE`]. Returns it and whether
    /// it is complete.
    pub fn open_or_create(source: &dyn DenseSource, recording: Option<(&Path, &str)>) -> StoreResult<(Self, bool)> {
        let Some((path, id)) = recording else { return Ok((Self::in_memory(source, MEMORY_BASE)?, false)) };
        let identity = PyramidIdentity::of(path, id, source)?;
        let file = pyramid_path(path, id);
        if let Some(pyramid) = Self::open_file(&file, &identity, FILE_BASE)? {
            let complete = pyramid.is_complete();
            return Ok((pyramid, complete));
        }
        match Self::create_file(&file, &identity, FILE_BASE) {
            Ok(pyramid) => Ok((pyramid, false)),
            Err(e) => {
                tracing::warn!("cannot write {}: {e}; keeping the min/max pyramid in memory", file.display());
                Ok((Self::in_memory(source, MEMORY_BASE)?, false))
            }
        }
    }

    /// The file behind this pyramid, if any.
    pub fn path(&self) -> Option<&Path> {
        self.storage.path()
    }

    pub fn base(&self) -> u64 {
        self.layout.base
    }

    pub fn samples(&self) -> u64 {
        self.layout.samples
    }

    /// Samples per page (the unit of filling).
    pub fn page_samples(&self) -> u64 {
        self.layout.page_samples
    }

    pub(super) fn page_ready(&self, page: u64) -> bool {
        self.ready[(page / 64) as usize].load(Ordering::Acquire) & (1 << (page % 64)) != 0
    }

    pub(super) fn bucket_ready(&self, level: usize, bucket: u64) -> bool {
        if level <= self.layout.page_level {
            self.page_ready(bucket * self.layout.levels[level].bucket / self.layout.page_samples)
        } else {
            self.upper[level - self.layout.page_level - 1][bucket as usize].load(Ordering::Acquire) == DONE
        }
    }

    pub(super) fn pages_of(&self, start: u64, end: u64) -> std::ops::Range<u64> {
        let end = end.min(self.layout.samples);
        if start >= end { 0..0 } else { start / self.layout.page_samples..end.div_ceil(self.layout.page_samples) }
    }

    /// Whether every page holding samples `start..end` is built.
    pub fn covers(&self, start: u64, end: u64) -> bool {
        self.pages_of(start, end).all(|p| self.page_ready(p))
    }

    /// Whether every bucket of every level is built.
    pub fn is_complete(&self) -> bool {
        let top = self.layout.levels.len() - 1;
        if top > self.layout.page_level { self.bucket_ready(top, 0) } else { self.covers(0, self.layout.samples) }
    }

    pub(super) fn slot(&self, level: usize, channel: usize, bucket: u64) -> *mut [f32; 2] {
        // SAFETY: `Layout::slot` stays inside the mapping of `layout.bytes`.
        unsafe { self.storage.ptr().add(self.layout.slot(level, channel, bucket)).cast() }
    }

    pub(super) fn get(&self, level: usize, channel: usize, bucket: u64) -> [f32; 2] {
        // SAFETY: callers read only built buckets (see the `Sync` note).
        unsafe { self.slot(level, channel, bucket).read_unaligned() }
    }

    pub(super) fn set(&self, level: usize, channel: usize, bucket: u64, value: [f32; 2]) {
        // SAFETY: callers write only buckets they own (see the `Sync` note).
        unsafe { self.slot(level, channel, bucket).write_unaligned(value) }
    }
}


fn check_base(base: u64) -> StoreResult<()> {
    if base == 0 {
        return Err(StoreError::InvalidConfig("min/max pyramid base must be at least 1 sample".into()));
    }
    Ok(())
}

