//! Frames between programs on the same machine (feature `shm`, Unix): a broadcast ring in a
//! memory-mapped file (under `/dev/shm`, memory only), so a recorder or a sorter next to a device
//! reads its streams without going through the network stack.
//!
//! One [`Writer`], any number of [`Reader`]s, each at its own pace. The writer never waits: it
//! overwrites the oldest slot. A reader that falls behind is told how many frames it lost
//! ([`Received::lost`]) and goes on from the oldest frame still there. Frames come out exactly as
//! they went in, every field and byte (they are stored as [`crate::datagram::encode`] writes
//! them).
//!
//! Layout: a 64-byte header (magic, version, slots, slot size, frames written), then `slots`
//! slots of `16 + slot_bytes`: a stamp (`2n + 1` while frame `n` is written, `2n + 2` once
//! written), the frame's length, its bytes. A reader copies a slot out and checks the stamp did
//! not change meanwhile (a seqlock): a frame overwritten while read is counted lost, never
//! returned torn.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering, fence};

use memmap2::{Mmap, MmapMut};

use crate::Frame;
use crate::datagram::{self, HEADER_BYTES};

const MAGIC: u64 = u64::from_le_bytes(*b"KSHMRNG1");
const VERSION: u64 = 1;
const HEAD: usize = 64;
const SLOT_HEAD: usize = 16;
// Header fields (u64 each): magic @0, version @8, slots @16, slot bytes @24, written @32

/// Why a ring could not be made or opened.
#[derive(Debug, thiserror::Error)]
pub enum ShmError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path}: not a kitchen-stream ring (or another version)")]
    NotARing { path: PathBuf },
    #[error("a frame of {bytes} bytes does not fit a slot of {slot_bytes}")]
    TooLarge { bytes: usize, slot_bytes: usize },
}

/// The ring for `name` in the machine's shared memory (`/dev/shm/<name>` on Linux; the system's
/// temporary folder elsewhere).
pub fn path_for(name: &str) -> PathBuf {
    let shm = Path::new("/dev/shm");
    if shm.is_dir() { shm.join(name) } else { std::env::temp_dir().join(name) }
}

fn atomic(map: &[u8], at: usize) -> &AtomicU64 {
    debug_assert!(at.is_multiple_of(8) && at + 8 <= map.len());
    // SAFETY: the map is page-aligned and `at` a multiple of 8 inside it; the ring's u64 fields
    // are only ever accessed atomically
    unsafe { &*(map.as_ptr().add(at) as *const AtomicU64) }
}

fn slot_at(slot_bytes: usize, slots: u64, n: u64) -> usize {
    HEAD + (n % slots) as usize * (SLOT_HEAD + slot_bytes)
}

/// Writes frames into a ring; removes its file when dropped.
pub struct Writer {
    map: MmapMut,
    path: PathBuf,
    slots: u64,
    slot_bytes: usize,
    written: u64,
}

impl Writer {
    /// A new ring at `path` of `slots` frames of at most `slot_bytes` bytes each (header
    /// included: [`HEADER_BYTES`] + the frame's data). An older ring there is replaced.
    pub fn create(path: impl AsRef<Path>, slots: usize, slot_bytes: usize) -> Result<Self, ShmError> {
        let path = path.as_ref().to_path_buf();
        let io_err = |source| ShmError::Io { path: path.clone(), source };
        let slot_bytes = slot_bytes.max(HEADER_BYTES).next_multiple_of(8);
        let slots = slots.max(2) as u64;
        let total = HEAD + slots as usize * (SLOT_HEAD + slot_bytes);
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).map_err(io_err)?;
        file.set_len(total as u64).map_err(io_err)?;
        // SAFETY: the file is ours, just sized; readers only read it
        let mut map = unsafe { MmapMut::map_mut(&file) }.map_err(io_err)?;
        map[8..16].copy_from_slice(&VERSION.to_le_bytes());
        map[16..24].copy_from_slice(&slots.to_le_bytes());
        map[24..32].copy_from_slice(&(slot_bytes as u64).to_le_bytes());
        atomic(&map, 32).store(0, Ordering::Relaxed);
        // The magic last: a reader that sees it sees the rest
        atomic(&map, 0).store(MAGIC, Ordering::Release);
        Ok(Self { map, path, slots, slot_bytes, written: 0 })
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Frames written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// The largest frame data a slot takes.
    pub fn max_data(&self) -> usize {
        self.slot_bytes - HEADER_BYTES
    }

    /// Writes `frame` over the oldest slot; never waits.
    pub fn write(&mut self, frame: &Frame) -> Result<(), ShmError> {
        let bytes = HEADER_BYTES + frame.data.len();
        if bytes > self.slot_bytes {
            return Err(ShmError::TooLarge { bytes, slot_bytes: self.slot_bytes });
        }
        let n = self.written;
        let at = slot_at(self.slot_bytes, self.slots, n);
        atomic(&self.map, at).store(2 * n + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.map[at + 8..at + 16].copy_from_slice(&(bytes as u64).to_le_bytes());
        let body = at + SLOT_HEAD;
        self.map[body..body + HEADER_BYTES].copy_from_slice(&datagram::whole_header(frame));
        self.map[body + HEADER_BYTES..body + bytes].copy_from_slice(&frame.data);
        atomic(&self.map, at).store(2 * n + 2, Ordering::Release);
        self.written = n + 1;
        atomic(&self.map, 32).store(self.written, Ordering::Release);
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A frame read from a ring, and the frames lost just before it (overwritten before they were
/// read).
#[derive(Debug, Clone, PartialEq)]
pub struct Received {
    pub frame: Frame,
    pub lost: u64,
}

/// Reads a ring's frames in order, at its own pace.
pub struct Reader {
    map: Mmap,
    _file: File,
    slots: u64,
    slot_bytes: usize,
    next: u64,
    lost: u64,
    buf: Vec<u8>,
}

impl Reader {
    /// Opens the ring at `path`, starting at the next frame written (what is there already is
    /// skipped: [`Reader::from_oldest`] to read it).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ShmError> {
        let path = path.as_ref().to_path_buf();
        let io_err = |source| ShmError::Io { path: path.clone(), source };
        let file = File::open(&path).map_err(io_err)?;
        // SAFETY: shared memory another program writes; read only through atomics and copies
        // checked by the seqlock
        let map = unsafe { Mmap::map(&file) }.map_err(io_err)?;
        if map.len() < HEAD || atomic(&map, 0).load(Ordering::Acquire) != MAGIC {
            return Err(ShmError::NotARing { path });
        }
        let u64_at = |i: usize| u64::from_le_bytes(map[i..i + 8].try_into().expect("8 bytes"));
        let (version, slots, slot_bytes) = (u64_at(8), u64_at(16), u64_at(24) as usize);
        if version != VERSION || slots < 2 || map.len() < HEAD + slots as usize * (SLOT_HEAD + slot_bytes) {
            return Err(ShmError::NotARing { path });
        }
        let next = atomic(&map, 32).load(Ordering::Acquire);
        Ok(Self { map, _file: file, slots, slot_bytes, next, lost: 0, buf: Vec::with_capacity(slot_bytes) })
    }

    /// Starts at the oldest frame still in the ring instead.
    pub fn from_oldest(mut self) -> Self {
        let written = atomic(&self.map, 32).load(Ordering::Acquire);
        self.next = written.saturating_sub(self.slots - 1);
        self
    }

    /// Frames lost so far (overwritten before this reader got to them).
    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// The next frame, if one was written since; never waits.
    pub fn try_next(&mut self) -> Option<Received> {
        let mut lost = 0;
        loop {
            let written = atomic(&self.map, 32).load(Ordering::Acquire);
            if self.next >= written {
                self.lost += lost;
                return None;
            }
            // Too far behind: what is left of the oldest is being overwritten
            if written - self.next >= self.slots {
                let oldest = written - (self.slots - 1);
                lost += oldest - self.next;
                self.next = oldest;
            }
            let n = self.next;
            let at = slot_at(self.slot_bytes, self.slots, n);
            let stamp = atomic(&self.map, at).load(Ordering::Acquire);
            if stamp != 2 * n + 2 {
                if stamp > 2 * n + 2 {
                    // Overwritten by a later frame
                    lost += 1;
                    self.next += 1;
                    continue;
                }
                // Still being written: not there yet
                self.lost += lost;
                return None;
            }
            let len = u64::from_le_bytes(self.map[at + 8..at + 16].try_into().expect("8 bytes")) as usize;
            let len = len.min(self.slot_bytes);
            self.buf.clear();
            self.buf.extend_from_slice(&self.map[at + SLOT_HEAD..at + SLOT_HEAD + len]);
            fence(Ordering::Acquire);
            self.next += 1;
            if atomic(&self.map, at).load(Ordering::Relaxed) != stamp {
                // Overwritten while copied: never returned torn
                lost += 1;
                continue;
            }
            let Some(frame) = datagram::decode(&self.buf) else {
                lost += 1;
                continue;
            };
            self.lost += lost;
            return Some(Received { frame, lost });
        }
    }
}
