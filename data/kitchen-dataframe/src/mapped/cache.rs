//! The folder column files are kept in.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::column::io;
use super::task::Progress;
use crate::{Table, TableResult};

/// A file as it was: its size and when it was last written; a folder (Zarr): of all its files. Another
/// state is another file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SourceState {
    /// Bytes.
    pub size: u64,
    /// Last written, in milliseconds since 1970.
    pub modified_ms: u64,
    /// A folder's files: their names, sizes and dates, as one number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u64>,
}

impl SourceState {
    /// The state of `path` now; none when it is not there. A folder is walked (blocking).
    pub fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        if !m.is_dir() {
            return Some(Self { size: m.len(), modified_ms: modified(&m), files: None });
        }
        let mut state = Self { size: 0, modified_ms: 0, files: Some(0) };
        state.add(path, path)?;
        // Read by programs whose whole numbers stop at 2^53
        state.files = state.files.map(|h| h & ((1 << 53) - 1));
        Some(state)
    }

    fn add(&mut self, root: &Path, dir: &Path) -> Option<()> {
        for e in std::fs::read_dir(dir).ok()? {
            let e = e.ok()?;
            // Links are not followed
            let m = e.metadata().ok()?;
            if m.is_dir() {
                self.add(root, &e.path())?;
                continue;
            }
            let name = e.path().strip_prefix(root).ok()?.to_string_lossy().into_owned();
            let file = hash(&format!("{name}\n{}\n{}", m.len(), modified(&m)));
            self.size += m.len();
            self.modified_ms = self.modified_ms.max(modified(&m));
            // In any order
            self.files = self.files.map(|h| h.wrapping_add(file));
        }
        Some(())
    }
}

fn modified(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

pub(super) fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// A folder of column files: one folder per table. The least recently used tables go first when it
/// is over its limit.
#[derive(Clone, Debug)]
pub struct Cache {
    /// The folder.
    pub dir: PathBuf,
    /// Its limit, in bytes.
    pub limit: u64,
}

/// Marks when a table's folder was last used.
const USED: &str = ".used";

impl Cache {
    /// The cache in `dir`: at most `$KITCHEN_CACHE_GB` (20) gigabytes.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let gb = std::env::var("KITCHEN_CACHE_GB")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(20.0);
        Self { dir: dir.into(), limit: (gb * 1e9) as u64 }
    }

    /// The folder for the file at `path` in `state`.
    pub fn folder_of(&self, path: &Path, state: SourceState) -> PathBuf {
        let whole = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let h = hash(&format!("{}\n{}\n{}\n{:?}", whole.display(), state.size, state.modified_ms, state.files));
        let stem: String = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(40)
            .collect();
        self.dir.join(format!("{stem}-{h:016x}"))
    }

    /// Fills `folder` with `fill` when it has no table yet, whole or not at all: `fill` writes beside
    /// it, and a stopped one leaves no half table. Marks it used.
    pub(super) fn make(
        &self,
        folder: &Path,
        progress: &Progress,
        fill: impl FnOnce(&Path) -> TableResult<()>,
    ) -> TableResult<()> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let list = folder.join("columns.txt");
        if !list.is_file() {
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut part = folder.as_os_str().to_owned();
            part.push(format!(".part-{}-{n}", std::process::id()));
            let part = PathBuf::from(part);
            std::fs::create_dir_all(&part).map_err(io(&part))?;
            let made = fill(&part).and_then(|()| {
                // Code's columns of the same table may be there
                let _ = std::fs::remove_dir_all(folder);
                std::fs::rename(&part, folder).map_err(io(folder))
            });
            if let Err(e) = made {
                let _ = std::fs::remove_dir_all(&part);
                progress.check()?;
                // Another window may have made it meanwhile
                if !list.is_file() {
                    return Err(e);
                }
            }
        }
        self.touch(folder);
        self.prune(std::slice::from_ref(&folder.to_path_buf()));
        Ok(())
    }

    /// The table [`Self::make`] put in `folder`, mapped.
    pub(super) fn table(&self, folder: &Path) -> TableResult<Table> {
        let list = folder.join("columns.txt");
        let names = std::fs::read_to_string(&list).map_err(io(&list))?;
        let columns: Vec<(String, PathBuf)> =
            names.lines().enumerate().map(|(i, n)| (name_of(n), folder.join(format!("{i}.arrow")))).collect();
        Table::of_column_files(&columns)
    }

    /// Marks `folder` used now.
    pub fn touch(&self, folder: &Path) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = std::fs::write(folder.join(USED), now.to_string());
    }

    /// Removes the least recently used tables until it is within its limit; those in `keep` stay
    /// (they are open).
    pub fn prune(&self, keep: &[PathBuf]) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let mut folders: Vec<(u128, u64, PathBuf)> = entries
            .flatten()
            .map(|e| e.path())
            // One being made is not a table yet
            .filter(|p| p.is_dir() && !p.to_string_lossy().contains(".part-"))
            .map(|p| {
                let used = std::fs::read_to_string(p.join(USED)).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
                (used, size_of(&p), p)
            })
            .collect();
        let mut total: u64 = folders.iter().map(|f| f.1).sum();
        folders.sort();
        for (_, size, p) in folders {
            if total <= self.limit {
                return;
            }
            if !keep.contains(&p) && std::fs::remove_dir_all(&p).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

// A name on one line
pub(super) fn line_of(name: &str) -> String {
    name.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

pub(super) fn name_of(line: &str) -> String {
    let mut out = String::new();
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => {}
            },
            (c, _) => out.push(c),
        }
    }
    out
}

fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size_of(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file changed, added or removed inside a folder is another state of the folder.
    #[test]
    fn a_folder_is_all_its_files() {
        let d = std::env::temp_dir().join(format!("kitchen-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("x/c")).unwrap();
        std::fs::write(d.join("x/c/0"), "ab").unwrap();
        let first = SourceState::of(&d).unwrap();
        assert_eq!((SourceState::of(&d).unwrap(), first.size), (first, 2));
        std::fs::write(d.join("x/c/0"), "abc").unwrap();
        let changed = SourceState::of(&d).unwrap();
        assert_ne!(changed, first);
        std::fs::write(d.join("x/c/1"), "").unwrap();
        assert_ne!(SourceState::of(&d).unwrap(), changed);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(SourceState::of(&d), None);
    }
}
