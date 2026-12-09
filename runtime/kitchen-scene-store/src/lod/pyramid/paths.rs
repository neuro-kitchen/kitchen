//! Where a pyramid file is kept, and what it was built from: `<dir>/cache/<file name>.cache/`
//! beside the recording, `raw/<rec_uuid>_<source>.minmax` for the recording's own pyramid,
//! `drv/<drv_uuid>_drv_<source>.minmax` for a derived chain's. The recording itself is never
//! written.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::storage::{HEADER_BYTES, MAGIC, VERSION};
use crate::error::{StoreError, StoreResult};
use crate::source::DenseSource;

/// Generates a random UUIDv4 string (`xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx`).
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn sanitize(s: &str, fallback: &str) -> String {
    let id: String =
        s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if id.is_empty() { fallback.to_string() } else { id }
}

/// `<dir>/cache/<file name>.cache` for the recording at `path`.
pub fn cache_dir(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map_or_else(|| "recording".into(), |n| n.to_string_lossy().into_owned());
    dir.join("cache").join(format!("{name}.cache"))
}

/// Persistent UUID tag for the recording at `path`, stored in `<dir>/cache/<file name>.cache/id`.
/// Created once on first open and reused across restarts.
pub fn recording_uuid(path: &Path) -> StoreResult<String> {
    let dir = cache_dir(path);
    let id_file = dir.join("id");
    if let Ok(existing) = fs::read_to_string(&id_file) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    fs::create_dir_all(&dir).map_err(|e| StoreError::Io(format!("{}: {e}", dir.display())))?;
    let id = new_uuid();
    // Create atomically if another thread/process didn't beat us to it
    match OpenOptions::new().write(true).create_new(true).open(&id_file) {
        Ok(mut f) => {
            use std::io::Write;
            f.write_all(id.as_bytes()).map_err(|e| StoreError::Io(format!("{}: {e}", id_file.display())))?;
            Ok(id)
        }
        Err(_) => {
            let existing =
                fs::read_to_string(&id_file).map_err(|e| StoreError::Io(format!("{}: {e}", id_file.display())))?;
            let trimmed = existing.trim();
            if trimmed.is_empty() { Ok(id) } else { Ok(trimmed.to_string()) }
        }
    }
}

/// `<dir>/cache/<file name>.cache/raw/<rec_uuid>_<source id>.minmax` for the recording at `path`.
pub fn pyramid_path(path: &Path, source_id: &str) -> PathBuf {
    let rec_id = recording_uuid(path).unwrap_or_else(|_| "raw".to_string());
    let id = sanitize(source_id, "main");
    cache_dir(path).join("raw").join(format!("{rec_id}_{id}.minmax"))
}

/// `<dir>/cache/<file name>.cache/drv/<drv_uuid>_drv_<source id>.minmax` for a derived chain on
/// `source_id` of the recording at `path`.
pub fn drv_pyramid_path(path: &Path, source_id: &str, drv_id: &str) -> PathBuf {
    let id = sanitize(source_id, "main");
    let drv = sanitize(drv_id, "drv");
    cache_dir(path).join("drv").join(format!("{drv}_drv_{id}.minmax"))
}

/// What a pyramid file was built from; a mismatch means the recording (or derived chain) changed
/// and the file is rebuilt in place.
#[derive(Debug, Clone, PartialEq)]
pub struct PyramidIdentity {
    /// Source id within the recording (several signals can share one file).
    pub source_id: String,
    /// Size in bytes of the recording file (0 for folders).
    pub len: u64,
    /// Modification time of the recording (nanoseconds since the Unix epoch).
    pub mtime_ns: u64,
    pub channels: usize,
    pub samples: u64,
    pub sample_rate_hz: f64,
    /// Chain signature (all zeros for raw; SHA-256 of canonical ops + channels for derived chains).
    pub signature: [u8; 32],
}

impl PyramidIdentity {
    /// Identity of source `source_id` of the recording at `path` with `source`'s shape. For a
    /// folder store the modification time of its `zarr.json` is used when present.
    pub fn of(path: &Path, source_id: &str, source: &dyn DenseSource) -> StoreResult<Self> {
        let stamp =
            if path.is_dir() && path.join("zarr.json").exists() { path.join("zarr.json") } else { path.to_path_buf() };
        let meta = fs::metadata(&stamp).map_err(|e| StoreError::Io(format!("{}: {e}", stamp.display())))?;
        let mtime_ns =
            meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
        let info = source.shape();
        Ok(Self {
            source_id: source_id.to_string(),
            len: if path.is_dir() { 0 } else { meta.len() },
            mtime_ns,
            channels: info.channels,
            samples: info.samples,
            sample_rate_hz: info.rate,
            signature: [0u8; 32],
        })
    }

    /// The same identity tagged with a derived-chain signature.
    pub fn with_signature(mut self, signature: [u8; 32]) -> Self {
        self.signature = signature;
        self
    }

    /// Header with the complete flag cleared: magic, version, flag, identity, signature, source id.
    pub(super) fn header(&self, base: u64) -> Vec<u8> {
        let mut h = Vec::with_capacity(HEADER_BYTES);
        h.extend_from_slice(MAGIC);
        h.extend_from_slice(&VERSION.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        for v in [self.channels as u64, self.samples, base, self.len, self.mtime_ns, self.sample_rate_hz.to_bits()] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&self.signature);
        h.extend_from_slice(&(self.source_id.len() as u32).to_le_bytes());
        h.extend_from_slice(self.source_id.as_bytes());
        h.resize(HEADER_BYTES, 0);
        h
    }
}
