//! What a paired client may name. The runtime's own process may read and write any file its user
//! chose; a client over the network only what the served folder holds, and nothing that is there
//! is written over.

use std::path::{Component, Path, PathBuf};

use crate::calls::{Request, RuntimeError, Source, SourceView};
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
pub(crate) fn resolve(path: &Path) -> Option<PathBuf> {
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

/// A client's `request` with its files where they may be, or why it is refused; `doc` refuses a
/// document the client may not name.
pub(crate) fn confined(
    folder: &Path,
    app: &str,
    doc: &dyn Fn(&str) -> Reply<()>,
    mut request: Request,
) -> Reply<Request> {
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
        Request::SourceDescribe { path }
        | Request::SourceRange { path, .. }
        | Request::DocOpen { path, .. }
        | Request::SourceView { view: SourceView { path, .. } } => {
            *path = for_clients(folder, app, Path::new(path))?.to_string_lossy().into_owned();
        }
        // May be a name of the app's (an example), so it goes on as it is; the app checks it again
        Request::TableOpen { path, .. } => {
            for_clients(folder, app, Path::new(path))?;
        }
        Request::DocGet { doc: id }
        | Request::DocApply { doc: id, .. }
        | Request::DocUndo { doc: id, .. }
        | Request::DocSave { doc: id }
        | Request::DocClose { doc: id }
        | Request::DocDiscard { doc: id } => doc(id)?,
        Request::Subscribe { watch } => watch.docs.iter().try_for_each(|id| doc(id))?,
        // These name no file: ids the store or the app gave, and the app's own calls, whose paths
        // the app checks. `Docs` is answered with the documents a client may name
        Request::Hello { .. }
        | Request::Types
        | Request::Ops { .. }
        | Request::PipelineCheck { .. }
        | Request::RunWatch { .. }
        | Request::RunCancel { .. }
        | Request::Results { .. }
        | Request::ResultRead { .. }
        | Request::ResultArray { .. }
        | Request::ResultRange { .. }
        | Request::Lineage { .. }
        | Request::Sources
        | Request::AppCall { .. }
        | Request::TableRange { .. }
        | Request::TableClose { .. }
        | Request::Methods
        | Request::Docs => {}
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
        let doc = |id: &str| {
            if id == "doc-1" { Ok(()) } else { Err(RuntimeError::NotFound(id.into())) }
        };
        let confined = |folder: &Path, app: &str, request: Request| super::confined(folder, app, &doc, request);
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
        let open = |p: &str| confined(&dir, "lucem", Request::DocOpen { kind: "list".into(), path: p.into() });
        assert!(open("a.csv").is_ok() && open("/etc/passwd").is_err() && open(".lucem/authority").is_err());
        let view = |p: &str| {
            let view = SourceView { path: p.into(), ..Default::default() };
            confined(&dir, "lucem", Request::SourceView { view })
        };
        assert!(view("a.csv").is_ok() && view("../a.csv").is_err());
        let get = |id: &str| confined(&dir, "lucem", Request::DocGet { doc: id.into() });
        assert!(get("doc-1").is_ok() && get("doc-2").is_err());
        assert!(export("a.csv").is_err() && export("/tmp/b.csv").is_err() && export(".lucem/ops/x.py").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
