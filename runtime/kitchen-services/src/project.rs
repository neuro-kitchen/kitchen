//! The project folder every app uses (`knowledge/kitchen/07-project-folder.md`): a project is a
//! folder; `project.json` sits beside the data (what the project is), the app's own files in
//! `.<app>/` (`session.json`: what happened and where work was left; pipelines, recipes, ops,
//! presets, variables, console, authority, cache), and what the work made in `results/`. The
//! app writes `.<app>/.gitignore` (`cache/`). Older places are found once and moved.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The project's description file, beside the data.
pub const PROJECT_FILE: &str = "project.json";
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

    /// The project holding `data` (a file or a folder such as `rec.nwb.zarr`): its parent folder,
    /// or the project whose `.<app>/cache/` holds it (a processed view).
    pub fn of_data(data: &Path, app: &'static str) -> Self {
        let parent = data.parent().map(Path::to_path_buf).unwrap_or_default();
        let dot = format!(".{app}");
        let in_cache = parent.file_name().is_some_and(|n| n == "cache")
            && parent.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy() == dot);
        match parent.parent().and_then(Path::parent).filter(|_| in_cache) {
            Some(root) => Self::new(root.to_path_buf(), app),
            None => Self::new(parent, app),
        }
    }

    /// `project.json`.
    pub fn project_file(&self) -> PathBuf {
        self.root.join(PROJECT_FILE)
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

/// A data file of the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataFile {
    /// Its path, relative to the project when inside it.
    pub path: PathBuf,
    /// Its size in bytes.
    #[serde(default)]
    pub bytes: u64,
    /// A quick fingerprint (kitchen-downloads `quick_sha256`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_sha256: Option<String>,
}

/// `project.json`: what the project is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// Format version.
    pub kitchen_project: u32,
    /// Its name (the folder's, unless renamed).
    pub name: String,
    /// When it was made (Unix seconds).
    #[serde(default)]
    pub created_unix: u64,
    /// The app and version that made it.
    #[serde(default)]
    pub made_by: String,
    /// Its data files.
    #[serde(default)]
    pub data: Vec<DataFile>,
    /// The people who work on it.
    #[serde(default)]
    pub people: Vec<String>,
    /// The Python environment attached to it (a venv folder, relative to the project or
    /// absolute; `crate::python_env`). None: its `.venv`, else the app's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<PathBuf>,
}

impl ProjectFile {
    /// A new project file for `layout`'s folder, named after it (`made_by`: `dspk 0.0.15`).
    pub fn named(layout: &ProjectLayout, made_by: &str) -> ProjectFile {
        ProjectFile {
            kitchen_project: 1,
            name: layout.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            created_unix: web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            made_by: made_by.to_string(),
            data: Vec::new(),
            people: Vec::new(),
            python: None,
        }
    }

    /// Reads `project.json` of `layout`.
    pub fn read(layout: &ProjectLayout) -> Option<ProjectFile> {
        serde_json::from_str(&std::fs::read_to_string(layout.project_file()).ok()?).ok()
    }

    /// Writes it into `layout`'s folder.
    pub fn write(&self, layout: &ProjectLayout) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(layout.project_file(), text + "\n")
    }

    /// The project file of `layout` with `data` among its files (made when there is none,
    /// named after the folder; `made_by`: `dspk 0.0.15`). Written when it changed.
    pub fn record_data(layout: &ProjectLayout, data: DataFile, made_by: &str) -> std::io::Result<ProjectFile> {
        let mut p = ProjectFile::read(layout).unwrap_or_else(|| ProjectFile::named(layout, made_by));
        let rel = DataFile {
            path: data.path.strip_prefix(&layout.root).map(Path::to_path_buf).unwrap_or(data.path.clone()),
            ..data
        };
        match p.data.iter_mut().find(|d| d.path == rel.path) {
            Some(d) if *d == rel => return Ok(p),
            Some(d) => *d = rel,
            None => p.data.push(rel),
        }
        p.write(layout)?;
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_folder_is_laid_out_and_old_places_are_adopted() {
        let root = std::env::temp_dir().join(format!("kitchen-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("rec.bin"), b"raw").unwrap();
        let p = ProjectLayout::of_data(&root.join("rec.bin"), "dspk");
        assert_eq!(p.session_file(), root.join(".dspk/session.json"));
        assert_eq!(p.result("a.sorting.zarr"), root.join("results/a.sorting.zarr"));
        assert_eq!(p.cached("v.processed.zarr"), root.join(".dspk/cache/v.processed.zarr"));
        assert_eq!(
            ProjectLayout::of_data(&p.cached("v.processed.zarr"), "dspk").root,
            root,
            "a processed view is the project's"
        );
        assert!(p.writable());
        p.ensure().unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".dspk/.gitignore")).unwrap(), "# Remade on demand\ncache/\n");
        // The session that sat beside the data moves once
        std::fs::write(root.join("session.json"), b"{}").unwrap();
        assert!(ProjectLayout::adopt(&root.join("session.json"), &p.session_file()).unwrap());
        assert!(!ProjectLayout::adopt(&root.join("session.json"), &p.session_file()).unwrap());
        assert!(p.session_file().is_file() && !root.join("session.json").exists());
        // Results: new place first, old ones still found
        std::fs::create_dir_all(root.join("rec.old.sorting.zarr")).unwrap();
        std::fs::create_dir_all(p.result("rec.new.sorting.zarr")).unwrap();
        let found = p.results_where(|n| n.starts_with("rec.") && n.ends_with(".sorting.zarr"));
        assert_eq!(found, [p.result("rec.new.sorting.zarr"), root.join("rec.old.sorting.zarr")]);
        assert_eq!(p.find_result("rec.old.sorting.zarr"), Some(root.join("rec.old.sorting.zarr")));
        // project.json beside the data, the file recorded once
        let d = DataFile { path: root.join("rec.bin"), bytes: 3, quick_sha256: None };
        let made = ProjectFile::record_data(&p, d.clone(), "dspk 0.0.15").unwrap();
        assert_eq!(made.data[0].path, PathBuf::from("rec.bin"));
        assert_eq!(ProjectFile::record_data(&p, d, "dspk 0.0.15").unwrap().data.len(), 1);
        assert!(root.join("project.json").is_file());
        // A library recipe becomes the project's
        let lib = root.join("lib.json");
        std::fs::write(&lib, b"{}").unwrap();
        let ours = ProjectLayout::take_from_library(&lib, &p.recipes_dir()).unwrap();
        assert_eq!(ours, root.join(".dspk/recipes/lib.json"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
