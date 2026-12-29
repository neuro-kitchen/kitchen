//! `project.<app>.json`, beside the data: what the project is, its data and its results. Paths
//! inside the project are kept relative to it, so the folder moves as one; opening the file finds
//! everything it lists. The app's own keys share the file: kept as they are
//! ([`ProjectFile::app`]), so kitchen writing its part never drops the app's.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ProjectLayout;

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

/// Something the work made: a sorting, a processed recording, a table, a figure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultFile {
    /// Its path, relative to the project when inside it.
    pub path: PathBuf,
    /// What it is, in the app's words (`sorting`, `processed`, `table`, …).
    pub kind: String,
    /// The data it was made from (relative to the project when inside it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<PathBuf>,
    /// The app and version that made it.
    #[serde(default)]
    pub made_by: String,
    /// When it was made (Unix seconds).
    #[serde(default)]
    pub created_unix: u64,
}

/// The form of the file as this kitchen writes it (`kitchen_project`).
pub const PROJECT_VERSION: u32 = 1;

/// `project.<app>.json`: what the project is.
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
    /// What the work made.
    #[serde(default)]
    pub results: Vec<ResultFile>,
    /// Where results go when not `results/` beside the data (the user's choice; relative to the
    /// project or absolute).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results_dir: Option<PathBuf>,
    /// The people who work on it.
    #[serde(default)]
    pub people: Vec<String>,
    /// The Python environment attached to it (a venv folder, relative to the project or
    /// absolute; `crate::python_env`). None: its `.venv`, else the app's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<PathBuf>,
    /// The app's own keys, kept as they are.
    #[serde(flatten)]
    pub app: serde_json::Map<String, serde_json::Value>,
}

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl ProjectFile {
    /// A new project file for `layout`'s folder, named after it (`made_by`: `dspk 0.0.17`).
    pub fn named(layout: &ProjectLayout, made_by: &str) -> ProjectFile {
        ProjectFile {
            kitchen_project: PROJECT_VERSION,
            name: layout.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            created_unix: unix_now(),
            made_by: made_by.to_string(),
            data: Vec::new(),
            results: Vec::new(),
            results_dir: None,
            people: Vec::new(),
            python: None,
            app: serde_json::Map::new(),
        }
    }

    /// Reads `layout`'s project file.
    pub fn read(layout: &ProjectLayout) -> Option<ProjectFile> {
        serde_json::from_str(&std::fs::read_to_string(layout.project_file()).ok()?).ok()
    }

    /// Writes it into `layout`'s folder. One a newer program made, in a form this one does not know,
    /// is not written over: it is read as far as it is understood, and stays as it is.
    pub fn write(&self, layout: &ProjectLayout) -> std::io::Result<()> {
        let form =
            |text: String| serde_json::from_str::<serde_json::Value>(&text).ok()?.get("kitchen_project")?.as_u64();
        let there = std::fs::read_to_string(layout.project_file()).ok().and_then(form);
        if there.is_some_and(|form| form > u64::from(PROJECT_VERSION)) {
            let name = layout.project_file().display().to_string();
            return Err(std::io::Error::other(format!("{name} was made by a newer app: update this one to change it")));
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(layout.project_file(), text + "\n")
    }

    /// `layout`'s project file, or a new one named after the folder.
    pub fn read_or_new(layout: &ProjectLayout, made_by: &str) -> ProjectFile {
        ProjectFile::read(layout).unwrap_or_else(|| ProjectFile::named(layout, made_by))
    }

    /// `path` as kept in the file: relative to the project when inside it.
    pub fn relative(layout: &ProjectLayout, path: &Path) -> PathBuf {
        path.strip_prefix(&layout.root).map(Path::to_path_buf).unwrap_or_else(|_| path.to_path_buf())
    }

    /// A path of the file, on disk.
    pub fn resolve(layout: &ProjectLayout, path: &Path) -> PathBuf {
        if path.is_absolute() { path.to_path_buf() } else { layout.root.join(path) }
    }

    /// Where results go: the user's folder, else `results/` beside the data.
    pub fn results_dir(&self, layout: &ProjectLayout) -> PathBuf {
        self.results_dir.as_deref().map_or_else(|| layout.results_dir(), |d| Self::resolve(layout, d))
    }

    /// The results of `kind` that are on disk, oldest first.
    pub fn results_of(&self, layout: &ProjectLayout, kind: &str) -> Vec<PathBuf> {
        let mut found: Vec<&ResultFile> = self.results.iter().filter(|r| r.kind == kind).collect();
        found.sort_by_key(|r| r.created_unix);
        found.into_iter().map(|r| Self::resolve(layout, &r.path)).filter(|p| p.exists()).collect()
    }

    /// The project file of `layout` with `data` among its files (made when there is none,
    /// named after the folder; `made_by`: `dspk 0.0.17`). Written when it changed.
    pub fn record_data(layout: &ProjectLayout, data: DataFile, made_by: &str) -> std::io::Result<ProjectFile> {
        let mut p = Self::read_or_new(layout, made_by);
        let rel = DataFile { path: Self::relative(layout, &data.path), ..data };
        match p.data.iter_mut().find(|d| d.path == rel.path) {
            Some(d) if *d == rel => return Ok(p),
            Some(d) => *d = rel,
            None => p.data.push(rel),
        }
        p.write(layout)?;
        Ok(p)
    }

    /// The project file of `layout` with `result` among its results (one entry a path: a new run
    /// at the same path replaces it). Written.
    pub fn record_result(layout: &ProjectLayout, result: ResultFile, made_by: &str) -> std::io::Result<ProjectFile> {
        let mut p = Self::read_or_new(layout, made_by);
        let rel = ResultFile {
            path: Self::relative(layout, &result.path),
            from: result.from.iter().map(|f| Self::relative(layout, f)).collect(),
            ..result
        };
        match p.results.iter_mut().find(|r| r.path == rel.path) {
            Some(r) => *r = rel,
            None => p.results.push(rel),
        }
        p.write(layout)?;
        Ok(p)
    }

    /// The project file of `layout` without the result at `path` (deleted, or no longer the
    /// project's). Written when it changed.
    pub fn forget_result(layout: &ProjectLayout, path: &Path) -> std::io::Result<Option<ProjectFile>> {
        let Some(mut p) = Self::read(layout) else { return Ok(None) };
        let rel = Self::relative(layout, path);
        let before = p.results.len();
        p.results.retain(|r| r.path != rel);
        if p.results.len() != before {
            p.write(layout)?;
        }
        Ok(Some(p))
    }
}
