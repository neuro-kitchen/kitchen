//! The project folder every app uses (`knowledge/kitchen/07-project-folder.md`): a project is a
//! folder; `project.<app>.json` sits beside the data (what the project is, its data and results:
//! [`ProjectFile`]), the app's own files in
//! `.<app>/` (`session.json`: what happened and where work was left; pipelines, recipes, ops,
//! presets, variables, console, authority, cache), and what the work made in `results/`. The
//! app writes `.<app>/.gitignore` (`cache/`). Older places are found once and moved.

use std::path::{Path, PathBuf};

mod file;

pub use file::{DataFile, ProjectFile, ResultFile, unix_now};

/// The session file, in the app's folder.
pub const SESSION_FILE: &str = "session.json";
/// What the work made.
pub const RESULTS: &str = "results";

/// A project folder as one app sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLayout {
    /// The folder.
    pub root: PathBuf,
    /// The app's name (`dspk`, `lucem`, `garnish`): its folder is `.<app>`.
    pub app: &'static str,
}

impl ProjectLayout {
    /// The project in `root`, for `app`.
    pub fn new(root: impl Into<PathBuf>, app: &'static str) -> Self {
        Self { root: root.into(), app }
    }

    /// The project holding `data` (a file or a folder such as `rec.nwb.zarr`): its parent folder;
    /// the project whose `.<app>/cache/` holds it (a processed view); or the project whose
    /// `results/` holds it (a result of a result stays in the same project, never in
    /// `results/results/`). A data folder that happens to be named `results` and has its own
    /// project file is its own project.
    pub fn of_data(data: &Path, app: &'static str) -> Self {
        let parent = data.parent().map(Path::to_path_buf).unwrap_or_default();
        let dot = format!(".{app}");
        let in_cache = parent.file_name().is_some_and(|n| n == "cache")
            && parent.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy() == dot);
        if let Some(root) = parent.parent().and_then(Path::parent).filter(|_| in_cache) {
            return Self::new(root.to_path_buf(), app);
        }
        let in_results = parent.file_name().is_some_and(|n| n == RESULTS)
            && !Self::new(parent.clone(), app).project_file().exists();
        match parent.parent().filter(|_| in_results) {
            Some(root) => Self::new(root.to_path_buf(), app),
            None => Self::new(parent, app),
        }
    }

    /// `project.<app>.json`: the app's project file, beside the data.
    pub fn project_file(&self) -> PathBuf {
        self.root.join(format!("project.{}.json", self.app))
    }
    /// `.<app>/`.
    pub fn app_dir(&self) -> PathBuf {
        self.root.join(format!(".{}", self.app))
    }
    /// `.<app>/session.json`.
    pub fn session_file(&self) -> PathBuf {
        self.app_dir().join(SESSION_FILE)
    }
    /// `results/`.
    pub fn results_dir(&self) -> PathBuf {
        self.root.join(RESULTS)
    }
    /// `results/<name>`.
    pub fn result(&self, name: &str) -> PathBuf {
        self.results_dir().join(name)
    }
    /// `.<app>/pipelines/`.
    pub fn pipelines_dir(&self) -> PathBuf {
        self.app_dir().join("pipelines")
    }
    /// `.<app>/recipes/`.
    pub fn recipes_dir(&self) -> PathBuf {
        self.app_dir().join("recipes")
    }
    /// `.<app>/ops/`: the project's scripts.
    pub fn ops_dir(&self) -> PathBuf {
        self.app_dir().join("ops")
    }
    /// `.<app>/presets/`.
    pub fn presets_dir(&self) -> PathBuf {
        self.app_dir().join("presets")
    }
    /// `.<app>/variables/`: tables code reaches by name.
    pub fn variables_dir(&self) -> PathBuf {
        self.app_dir().join("variables")
    }
    /// `.<app>/console/`.
    pub fn console_dir(&self) -> PathBuf {
        self.app_dir().join("console")
    }
    /// `.<app>/authority/`: the project's server certificates.
    pub fn authority_dir(&self) -> PathBuf {
        self.app_dir().join("authority")
    }
    /// `.<app>/cache/`: remade on demand, safe to delete.
    pub fn cache_dir(&self) -> PathBuf {
        self.app_dir().join("cache")
    }
    /// `.<app>/cache/<name>`.
    pub fn cached(&self, name: &str) -> PathBuf {
        self.cache_dir().join(name)
    }

    /// Whether the app can write the folder.
    pub fn writable(&self) -> bool {
        let probe = self.root.join(format!(".{}-write-test-{}", self.app, std::process::id()));
        let ok = std::fs::write(&probe, b"").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    }

    /// Makes `.<app>/` with its `.gitignore` (`cache/`), keeping one already there.
    pub fn ensure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.app_dir())?;
        let ignore = self.app_dir().join(".gitignore");
        if !ignore.exists() {
            std::fs::write(ignore, "# Remade on demand\ncache/\n")?;
        }
        Ok(())
    }

    /// Moves `old` (an earlier place of a file) to `new` once: when `new` is not there yet.
    /// Returns whether it moved.
    pub fn adopt(old: &Path, new: &Path) -> std::io::Result<bool> {
        if new.exists() || !old.exists() {
            return Ok(false);
        }
        if let Some(dir) = new.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if std::fs::rename(old, new).is_err() {
            // Another disk: copy, then remove
            std::fs::copy(old, new)?;
            std::fs::remove_file(old)?;
        }
        Ok(true)
    }

    /// `name` among the results, else where results went before (beside the data).
    pub fn find_result(&self, name: &str) -> Option<PathBuf> {
        [self.result(name), self.root.join(name)].into_iter().find(|p| p.exists())
    }

    /// The results whose name passes `keep`: in `results/`, then the older ones beside the data.
    pub fn results_where(&self, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for dir in [self.results_dir(), self.root.clone()] {
            let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| keep(&n.to_string_lossy())))
                .collect();
            found.sort();
            out.extend(found);
        }
        out
    }

    /// A library item (a recipe or preset kept for every project) as the project's: copied into
    /// `dir` the first time (the project then opens without the library). Returns its path.
    pub fn take_from_library(item: &Path, dir: &Path) -> std::io::Result<PathBuf> {
        let name = item.file_name().ok_or_else(|| std::io::Error::other("no file name"))?;
        let ours = dir.join(name);
        if !ours.exists() {
            std::fs::create_dir_all(dir)?;
            std::fs::copy(item, &ours)?;
        }
        Ok(ours)
    }
}

#[cfg(test)]
mod tests;
