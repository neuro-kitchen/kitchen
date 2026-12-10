//! Which Python environment runs a project's scripts, the same in every app:
//!
//! 1. the venv attached to the project (`project.<app>.json`'s `python`, any folder: one shared by
//!    several projects, a conda env);
//! 2. the project's own `.venv`;
//! 3. the one activated in the shell the app started from (`$VIRTUAL_ENV`);
//! 4. the one chosen in Settings › Python tools, for every project
//!    ([`crate::python_tools::PythonTools::python_env`]).
//!
//! The app says which project is open ([`set_project`]); the Settings section reads it.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::env::{PythonEnv, PythonSource, venv_python};
use crate::project::{ProjectFile, ProjectLayout};

static PROJECT: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The open project's folder (none: no project), for Settings.
pub fn set_project(folder: Option<PathBuf>) {
    *PROJECT.write().unwrap_or_else(|e| e.into_inner()) = folder;
}

/// The open project's folder, as the app last said.
pub fn project() -> Option<PathBuf> {
    PROJECT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The venv attached to the project in `folder`, as written (relative to the folder, or
/// absolute).
pub fn attached(folder: &Path) -> Option<PathBuf> {
    ProjectFile::read(&ProjectLayout::new(folder, "")).and_then(|p| p.python)
}

/// Attaches the venv at `venv` to the project in `folder` (none: detaches it). Inside the folder
/// it is kept relative, so the project moves with it.
pub fn attach(folder: &Path, venv: Option<&Path>) -> Result<(), String> {
    if let Some(v) = venv
        && venv_python(v).is_none()
    {
        return Err(format!("{} is not a Python environment (no bin/python in it)", v.display()));
    }
    let layout = ProjectLayout::new(folder, "");
    let mut p = ProjectFile::read(&layout).unwrap_or_else(|| ProjectFile::named(&layout, ""));
    p.python = venv.map(|v| v.strip_prefix(folder).map(Path::to_path_buf).unwrap_or_else(|_| v.to_path_buf()));
    p.write(&layout).map_err(|e| format!("{}: {e}", layout.project_file().display()))
}

/// The environment for the project in `folder` (none: no project), in the order above.
pub fn for_project(folder: Option<&Path>) -> Option<PythonEnv> {
    let at = |root: PathBuf, source| venv_python(&root).map(|python| PythonEnv { root, python, source });
    folder
        .and_then(|f| attached(f).map(|v| f.join(v)).and_then(|r| at(r, PythonSource::Attached)))
        .or_else(|| folder.and_then(|f| at(f.join(".venv"), PythonSource::Project)))
        .or_else(|| {
            std::env::var_os("VIRTUAL_ENV")
                .filter(|v| !v.is_empty())
                .and_then(|v| at(PathBuf::from(v), PythonSource::Active))
        })
        .or_else(|| crate::python_tools::current().python_env.and_then(|r| at(r, PythonSource::Settings)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn venv(root: &Path) {
        let bin = if cfg!(windows) { root.join("Scripts") } else { root.join("bin") };
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(if cfg!(windows) { "python.exe" } else { "python" }), "").unwrap();
    }

    #[test]
    fn an_attached_venv_comes_before_the_projects_own() {
        let d = std::env::temp_dir().join(format!("kitchen-python-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (project, shared) = (d.join("project"), d.join("shared-env"));
        venv(&project.join(".venv"));
        venv(&shared);
        assert_eq!(for_project(Some(&project)).unwrap().source, PythonSource::Project);
        assert!(attach(&project, Some(&d.join("nothing"))).is_err(), "not an environment");
        attach(&project, Some(&shared)).unwrap();
        let env = for_project(Some(&project)).unwrap();
        assert_eq!((env.source, env.root), (PythonSource::Attached, shared.clone()));
        attach(&project, Some(&project.join(".venv"))).unwrap();
        assert_eq!(attached(&project), Some(PathBuf::from(".venv")), "kept relative inside the folder");
        attach(&project, None).unwrap();
        assert_eq!(attached(&project), None);
        std::fs::remove_dir_all(&d).ok();
    }
}
