//! The bytes behind a pyramid: an anonymous mapping (in memory; the OS commits only the pages
//! that are filled) or a file next to the recording (kept between sessions).
//!
//! Files live in `<dir>/cache/<file name>.cache/`:
//! - `raw/<rec_uuid>_<source>.minmax` ([`super::pyramid_path`]): the raw recording's min/max pyramid;
//! - `drv/<drv_uuid>_drv_<source>.minmax` ([`super::drv_pyramid_path`]): a derived chain's min/max pyramid.
//!
//! Layout on disk (version 2):
//! - `[0 .. HEADER_BYTES)`: header (magic, version, complete flag, identity, 32-byte chain signature,
//!   source id);
//! - `[HEADER_BYTES .. data_offset)`: persisted page-ready bitmap (one bit per page, padded to a
//!   4096-byte page boundary), so partial builds resume across restarts instead of starting over;
//! - `[data_offset .. bytes)`: level data, page-aligned.

use std::fs::{self, OpenOptions};

use super::paths::PyramidIdentity;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use crate::error::{StoreError, StoreResult};
use memmap2::{MmapMut, MmapRaw};

pub(super) const MAGIC: &[u8; 8] = b"DKMINMAX";
pub(super) const VERSION: u32 = 2;
/// Byte offset of the complete flag in the header.
const COMPLETE_AT: usize = 12;
/// Header bytes of a file; bitmap starts page-aligned after it.
pub const HEADER_BYTES: usize = 4096;
pub(super) const MAX_ID_BYTES: usize = 1024;

/// Page-aligned byte size of the persisted ready-page bitmap for `pages` pages.
pub(crate) fn bitmap_bytes(pages: u64) -> usize {
    let words = pages.div_ceil(64) as usize;
    let raw = words * std::mem::size_of::<u64>();
    raw.div_ceil(HEADER_BYTES) * HEADER_BYTES
}

/// Byte offset where level-0 data begins in a file with `pages` pages.
pub(crate) fn data_offset(pages: u64) -> usize {
    HEADER_BYTES + bitmap_bytes(pages)
}

pub(crate) struct Storage {
    /// The mapping; `None` for memory taken from the heap ([`Self::heap`]).
    map: Option<ManuallyDrop<MmapRaw>>,
    /// Zeroed heap memory and its length, where there are no anonymous mappings (a browser).
    heap: Option<(*mut u8, usize)>,
    /// The file, for file-backed storage.
    path: Option<PathBuf>,
    /// Length of the persisted ready-page bitmap in bytes (0 for in-memory storage).
    bitmap_bytes: usize,
}

impl Storage {
    /// `bytes` of zeroed anonymous memory.
    #[cfg(not(target_family = "wasm"))]
    pub fn memory(bytes: usize) -> StoreResult<Self> {
        let map = MmapMut::map_anon(bytes.max(1))?;
        Ok(Self { map: Some(ManuallyDrop::new(MmapRaw::from(map))), heap: None, path: None, bitmap_bytes: 0 })
    }

    /// `bytes` of zeroed memory from the heap: a browser has no anonymous mappings (all of it is
    /// committed at once, unlike a mapping).
    #[cfg(target_family = "wasm")]
    pub fn memory(bytes: usize) -> StoreResult<Self> {
        let _ = MmapMut::map_anon;
        let boxed = vec![0u8; bytes.max(1)].into_boxed_slice();
        let len = boxed.len();
        Ok(Self { map: None, heap: Some((Box::into_raw(boxed).cast::<u8>(), len)), path: None, bitmap_bytes: 0 })
    }

    /// Opens an existing file at `path` built from `identity` with level-0 bucket `base`, `bytes`
    /// long and `bitmap_words` ready-page words. Returns `(storage, ready_words, complete)` for
    /// both complete and partial builds; `None` when missing, wrong size, older version, or
    /// mismatched identity / chain signature.
    pub fn open_file(
        path: &Path,
        identity: &PyramidIdentity,
        base: u64,
        bytes: usize,
        bitmap_words: usize,
    ) -> StoreResult<Option<(Self, Vec<u64>, bool)>> {
        let Ok(file) = OpenOptions::new().read(true).write(true).open(path) else { return Ok(None) };
        if file.metadata().map(|m| m.len()).unwrap_or(0) != bytes as u64 {
            return Ok(None);
        }
        let map = MmapRaw::map_raw(&file)?;
        // SAFETY: the mapping is `bytes ≥ HEADER_BYTES + bitmap_bytes` long (checked above).
        let header = unsafe { std::slice::from_raw_parts(map.as_ptr(), HEADER_BYTES) };
        let expected = identity.header(base);
        let complete = u32::from_le_bytes(header[COMPLETE_AT..COMPLETE_AT + 4].try_into().expect("4 bytes")) == 1;
        if header[..COMPLETE_AT] != expected[..COMPLETE_AT] || header[COMPLETE_AT + 4..] != expected[COMPLETE_AT + 4..]
        {
            return Ok(None);
        }
        let bm_bytes = (bitmap_words * std::mem::size_of::<u64>()).div_ceil(HEADER_BYTES) * HEADER_BYTES;
        let mut ready_words = vec![0u64; bitmap_words];
        if !complete && bitmap_words > 0 {
            // SAFETY: `HEADER_BYTES + bitmap_words * 8 <= bytes`.
            let raw = unsafe { std::slice::from_raw_parts(map.as_ptr().add(HEADER_BYTES), bitmap_words * 8) };
            for (w, chunk) in ready_words.iter_mut().zip(raw.chunks_exact(8)) {
                *w = u64::from_le_bytes(chunk.try_into().expect("8 bytes"));
            }
        }
        Ok(Some((
            Self {
                map: Some(ManuallyDrop::new(map)),
                heap: None,
                path: Some(path.to_path_buf()),
                bitmap_bytes: bm_bytes,
            },
            ready_words,
            complete,
        )))
    }

    /// A new, empty file at `path` (replacing any other in place), `bytes` long, headed by
    /// `identity` with a zeroed ready-page bitmap.
    pub fn create_file(
        path: &Path,
        identity: &PyramidIdentity,
        base: u64,
        bytes: usize,
        bitmap_words: usize,
    ) -> StoreResult<Self> {
        if identity.source_id.len() > MAX_ID_BYTES {
            return Err(StoreError::InvalidConfig(format!("source id longer than {MAX_ID_BYTES} bytes")));
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| StoreError::Io(format!("{}: {e}", dir.display())))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        file.set_len(bytes as u64)?;
        let map = MmapRaw::map_raw(&file)?;
        let header = identity.header(base);
        // SAFETY: the mapping is `bytes ≥ HEADER_BYTES` long and nothing else uses it yet.
        unsafe { std::ptr::copy_nonoverlapping(header.as_ptr(), map.as_mut_ptr(), HEADER_BYTES) };
        let bm_bytes = (bitmap_words * std::mem::size_of::<u64>()).div_ceil(HEADER_BYTES) * HEADER_BYTES;
        Ok(Self {
            map: Some(ManuallyDrop::new(map)),
            heap: None,
            path: Some(path.to_path_buf()),
            bitmap_bytes: bm_bytes,
        })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn ptr(&self) -> *mut u8 {
        match (&self.map, self.heap) {
            (Some(map), _) => map.as_mut_ptr(),
            (None, Some((ptr, _))) => ptr,
            (None, None) => unreachable!("storage is a mapping or heap memory"),
        }
    }

    /// Persists one `u64` word of the ready-page bitmap into the mmapped file (no-op in memory).
    pub fn write_ready_word(&self, word_idx: usize, value: u64) {
        let Some(map) = self.map.as_ref().filter(|_| self.path.is_some() && self.bitmap_bytes > 0) else { return };
        let offset = HEADER_BYTES + word_idx * std::mem::size_of::<u64>();
        if offset + 8 <= HEADER_BYTES + self.bitmap_bytes {
            // SAFETY: within the mmapped bitmap region; callers pass the atomically updated word.
            unsafe { map.as_mut_ptr().add(offset).cast::<[u8; 8]>().write_unaligned(value.to_le_bytes()) };
        }
    }

    /// Flushes a complete file and only then sets its complete flag (nothing for memory).
    pub fn mark_complete(&self) -> StoreResult<()> {
        let Some(map) = self.map.as_ref().filter(|_| self.path.is_some()) else { return Ok(()) };
        map.flush()?;
        // SAFETY: the flag lies in the header, which only this call writes after creation.
        unsafe { map.as_mut_ptr().add(COMPLETE_AT).cast::<[u8; 4]>().write_unaligned(1u32.to_le_bytes()) };
        map.flush_range(0, HEADER_BYTES)?;
        Ok(())
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        if let Some(map) = self.map.as_mut() {
            // Persist any ready-page bitmap updates on clean shutdown so partial builds resume
            if self.path.is_some() && self.bitmap_bytes > 0 {
                let _ = map.flush_range(HEADER_BYTES, self.bitmap_bytes);
            }
            // SAFETY: not used after this point.
            unsafe { ManuallyDrop::drop(map) };
        }
        if let Some((ptr, len)) = self.heap.take() {
            // SAFETY: made by `Box::into_raw` of a `[u8]` of this length in `memory`, freed once.
            drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
        }
    }
}

// SAFETY: the heap memory is owned by the storage and used exactly as the mapping is (callers
// write disjoint ranges); `MmapRaw` itself is Send and Sync.
unsafe impl Send for Storage {}
unsafe impl Sync for Storage {}
