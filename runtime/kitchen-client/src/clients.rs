//! What a paired client may name. The runtime's own process may read and write any file its user
//! chose; a client over the network only what the served folder holds, and nothing that is there
//! is written over.

use std::path::{Component, Path, PathBuf};

use crate::calls::{Request, RuntimeError, Source};
use crate::runtime::Reply;

fn refused(path: &Path, why: &str) -> RuntimeError {
    RuntimeError::Forbidden(format!("{} {why}", path.display()))
}

/// `path` inside `folder`: a relative path without `..`, or an absolute one under it; anything
/// else is refused (a caller reads only what the runtime's folder holds). Links are followed, also
/// those on the way to a file that is not there yet. `folder` is canonical.
pub fn inside(folder: &Path, path: &Path) -> Result<PathBuf, RuntimeError> {
    let outside = || refused(path, "is outside the runtime's folder");
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(outside());
    }
    let full = if path.is_absolute() { path.to_path_buf() } else { folder.join(path) };
    let full = resolve(&full).ok_or_else(outside)?;
    if full.starts_with(folder) { Ok(full) } else { Err(outside()) }
}

/// `path` with its links followed: the part of it that is there, then the rest as it is. `None`
/// for a link that leads nowhere (a write would follow it).
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        match at.canonicalize() {
            Ok(found) => return Some(rest.iter().rev().fold(found, |p, name| p.join(name))),
            Err(_) if at.symlink_metadata().is_ok() => return None,
            Err(_) => {
                rest.push(at.file_name()?.to_os_string());
                at = at.parent()?;
            }
        }
    }
}

/// [`inside`], for a client of `app`: hidden files and folders are refused (the server's keys,
/// its store, its scripts), except the tables an app writes for its own runs (`.<app>/tables`).
pub fn for_clients(folder: &Path, app: &str, path: &Path) -> Result<PathBuf, RuntimeError> {
    let full = inside(folder, path)?;
    let rel = full.strip_prefix(folder).unwrap_or(&full);
    let tables = Path::new(&format!(".{app}")).join("tables");
    let rest = rel.strip_prefix(&tables).unwrap_or(rel);
    if rest.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err(refused(path, "is hidden: a client may not name it"));
    }
    Ok(full)
}

/// [`for_clients`], for a file to write: one that is not there.
pub fn new_for_clients(folder: &Path, app: &str, path: &Path) -> Result<PathBuf, RuntimeError> {
    let full = for_clients(folder, app, path)?;
    if full.exists() {
        return Err(refused(path, "is there: a client writes new files only"));
    }
    Ok(full)
}

/// A client's `request` with its files where they may be, or why it is refused.
pub(crate) fn confined(folder: &Path, app: &str, mut request: Request) -> Reply<Request> {
    let source = |s: &mut Source| -> Reply<()> {
        if let Source::Path { path, .. } = s {
            *path = for_clients(folder, app, path)?;
        }
        Ok(())
    };
    match &mut request {
        Request::Run { fillings, .. } => fillings.iter_mut().flat_map(|f| f.values_mut()).try_for_each(source)?,
        Request::Preview { filling, .. } => filling.values_mut().try_for_each(source)?,
        Request::ResultExport { path, .. } => *path = new_for_clients(folder, app, path)?,
        // The path checked is the one read: a link changed in between leads nowhere else
        Request::SourceDescribe { path } | Request::SourceRange { path, .. } => {
            *path = for_clients(folder, app, Path::new(path))?.to_string_lossy().into_owned();
        }
        // May be a name of the app's (an example), so it goes on as it is; the app checks it again
        Request::TableOpen { path, .. } => {
            for_clients(folder, app, Path::new(path))?;
        }
        _ => {}
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use kitchen_contract::{ContentId, Format, Pipeline, Type};

    use crate::calls::Target;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kitchen-clients-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".lucem/authority")).unwrap();
        std::fs::write(dir.join("a.csv"), "x").unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn a_client_names_no_hidden_file_and_writes_over_none() {
        let dir = folder("names");
        let ok = |p: &str| for_clients(&dir, "lucem", Path::new(p)).is_ok();
        assert!(ok("a.csv") && ok("new/b.csv") && ok(".lucem/tables/t.parquet"));
        assert!(!ok(".lucem/authority/ca.key.pem") && !ok(".env") && !ok("x/.git/config") && !ok(".dspk/tables/t"));
        assert!(!ok("/etc/passwd") && !ok("../a.csv"));
        assert!(new_for_clients(&dir, "lucem", Path::new("a.csv")).is_err());
        assert!(new_for_clients(&dir, "lucem", Path::new("b.csv")).is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp", dir.join("out")).unwrap();
            std::os::unix::fs::symlink("/tmp/not-there-kitchen", dir.join("dangling")).unwrap();
            assert!(!ok("out/new.csv"), "a new file through a link that leads out");
            assert!(!ok("dangling"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clients_runs_and_exports_stay_in_the_folder() {
        let dir = folder("requests");
        let run = |path: &str| {
            let source = Source::Path { path: path.into(), ty: Type::new("table"), format: Format("csv".into()) };
            let target = Target::Pipeline { pipeline: Pipeline::new("lucem") };
            let fillings = vec![BTreeMap::from([("t".to_string(), source)])];
            confined(&dir, "lucem", Request::Run { target, fillings, options: BTreeMap::new() })
        };
        let Ok(Request::Run { fillings, .. }) = run("a.csv") else { panic!("refused") };
        let Source::Path { path, .. } = &fillings[0]["t"] else { panic!("not a path") };
        assert_eq!(path, &dir.join("a.csv"), "a relative path is in the folder");
        let describe = confined(&dir, "lucem", Request::SourceDescribe { path: "a.csv".into() });
        let Ok(Request::SourceDescribe { path }) = describe else { panic!("refused") };
        assert_eq!(Path::new(&path), dir.join("a.csv"), "the path that was checked");
        assert!(run("/etc/passwd").is_err() && run(".lucem/authority").is_err());
        let export =
            |p: &str| confined(&dir, "lucem", Request::ResultExport { id: ContentId::of_bytes(b"x"), path: p.into() });
        assert!(export("b.csv").is_ok());
        assert!(export("a.csv").is_err() && export("/tmp/b.csv").is_err() && export(".lucem/ops/x.py").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
