//! Where the scripts are kept: files in a folder on the desktop ([`FileStore`]); in the browser,
//! where there is no file system, in memory, each save handed to the app ([`MemoryStore`]), which
//! keeps it (the browser's storage, the server, the opened folder).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Where the scripts are kept.
pub trait ScriptStore {
    /// Makes the folder, when missing.
    fn create_dir(&self, dir: &Path);
    /// The script files under `dir`, in its folders too (not hidden ones or build output), a few
    /// levels deep.
    fn list(&self, dir: &Path) -> Vec<PathBuf>;
    /// The text of `path`.
    fn read(&self, path: &Path) -> Option<String>;
    /// Writes `text` to `path`.
    fn write(&self, path: &Path, text: &str) -> Result<(), String>;
    /// Whether `path` exists.
    fn exists(&self, path: &Path) -> bool;
    /// Whether the scripts are files that other programs change (an external editor, git): the
    /// workspace then watches the open one and reads git's marks.
    fn is_files(&self) -> bool;
    /// The folders under `dir` (the tree shows an empty one too); none where folders exist only
    /// through their files.
    fn folders(&self, _dir: &Path) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Moves or renames a script or folder.
    fn rename(&self, _from: &Path, _to: &Path) -> Result<(), String> {
        Err("scripts cannot be renamed here".into())
    }
    /// Removes an empty folder.
    fn remove_dir(&self, _dir: &Path) -> Result<(), String> {
        Err("folders cannot be removed here".into())
    }
    /// Removes a script (a new one left as its template).
    fn remove(&self, _path: &Path) -> Result<(), String> {
        Err("scripts cannot be removed here".into())
    }
}

fn collect_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() && !skipped(&e.file_name().to_string_lossy()) {
            out.push(path.clone());
            if depth < 4 {
                collect_dirs(&path, depth + 1, out);
            }
        }
    }
}

/// Script files in a folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileStore;

/// Folders the scripts list skips.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "__pycache__"
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if skipped(&e.file_name().to_string_lossy()) {
            continue;
        }
        if path.is_dir() {
            if depth < 4 {
                collect(&path, depth + 1, out);
            }
        } else {
            out.push(path);
        }
    }
}

impl ScriptStore for FileStore {
    fn create_dir(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
    }

    fn list(&self, dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        collect(dir, 0, &mut out);
        out
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn write(&self, path: &Path, text: &str) -> Result<(), String> {
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn folders(&self, dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        collect_dirs(dir, 0, &mut out);
        out
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        if to.exists() {
            return Err(format!("{} is there already", to.display()));
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::rename(from, to).map_err(|e| format!("{}: {e}", from.display()))
    }

    fn remove_dir(&self, dir: &Path) -> Result<(), String> {
        std::fs::remove_dir(dir).map_err(|_| format!("{} is not empty: only an empty folder is removed", dir.display()))
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_files(&self) -> bool {
        true
    }
}

/// Called with each saved script: the app keeps it.
pub type OnSave = Rc<dyn Fn(&Path, &str)>;

/// Scripts in memory (the browser): the app fills it with what it kept and keeps each save.
#[derive(Clone, Default)]
pub struct MemoryStore {
    files: Rc<RefCell<BTreeMap<PathBuf, String>>>,
    on_save: Option<OnSave>,
}

impl MemoryStore {
    /// Holding `files` (path → text).
    pub fn new(files: impl IntoIterator<Item = (PathBuf, String)>) -> Self {
        Self { files: Rc::new(RefCell::new(files.into_iter().collect())), on_save: None }
    }

    /// Hands each save to `f`.
    pub fn on_save(mut self, f: impl Fn(&Path, &str) + 'static) -> Self {
        self.on_save = Some(Rc::new(f));
        self
    }

    /// Puts `text` at `path` without calling the save hook (a script read from where the app
    /// keeps them).
    pub fn insert(&self, path: impl Into<PathBuf>, text: impl Into<String>) {
        self.files.borrow_mut().insert(path.into(), text.into());
    }

    /// Every script held (path, text).
    pub fn files(&self) -> Vec<(PathBuf, String)> {
        self.files.borrow().iter().map(|(p, t)| (p.clone(), t.clone())).collect()
    }
}

impl ScriptStore for MemoryStore {
    fn create_dir(&self, _: &Path) {}

    fn remove(&self, path: &Path) -> Result<(), String> {
        self.files.borrow_mut().remove(path).map(|_| ()).ok_or_else(|| format!("no script {}", path.display()))
    }

    fn list(&self, dir: &Path) -> Vec<PathBuf> {
        self.files
            .borrow()
            .keys()
            .filter(|p| {
                p.strip_prefix(dir).is_ok_and(|rel| {
                    let n = rel.components().count();
                    (1..=5).contains(&n) && !rel.components().any(|c| skipped(&c.as_os_str().to_string_lossy()))
                })
            })
            .cloned()
            .collect()
    }

    fn read(&self, path: &Path) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }

    fn write(&self, path: &Path, text: &str) -> Result<(), String> {
        self.files.borrow_mut().insert(path.to_path_buf(), text.to_string());
        if let Some(f) = &self.on_save {
            f(path, text);
        }
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }

    fn is_files(&self) -> bool {
        false
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        let mut files = self.files.borrow_mut();
        let moved: Vec<PathBuf> = files.keys().filter(|p| p.starts_with(from)).cloned().collect();
        if moved.is_empty() {
            return Err(format!("no {}", from.display()));
        }
        for p in moved {
            let text = files.remove(&p).unwrap_or_default();
            let new = to.join(p.strip_prefix(from).unwrap_or(&p));
            let new = if p == from { to.to_path_buf() } else { new };
            files.insert(new.clone(), text.clone());
            if let Some(f) = &self.on_save {
                f(&new, &text);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_store_lists_its_folder_and_hands_on_saves() {
        let saved = Rc::new(RefCell::new(Vec::new()));
        let s = saved.clone();
        let store = MemoryStore::new([
            (PathBuf::from("/s/a.py"), "a = 1\n".to_string()),
            (PathBuf::from("/s/sub/b.rs"), "fn main() {}\n".to_string()),
            (PathBuf::from("/s/.hidden/c.py"), String::new()),
            (PathBuf::from("/other/d.py"), String::new()),
        ])
        .on_save(move |p, t| s.borrow_mut().push((p.to_path_buf(), t.to_string())));
        assert_eq!(store.list(Path::new("/s")), vec![PathBuf::from("/s/a.py"), PathBuf::from("/s/sub/b.rs")]);
        store.write(Path::new("/s/e.py"), "e = 2\n").unwrap();
        assert!(store.exists(Path::new("/s/e.py")));
        assert_eq!(store.read(Path::new("/s/e.py")).as_deref(), Some("e = 2\n"));
        assert_eq!(saved.borrow().as_slice(), [(PathBuf::from("/s/e.py"), "e = 2\n".to_string())]);
        store.insert("/s/f.py", "f");
        assert_eq!(saved.borrow().len(), 1);
    }
}
