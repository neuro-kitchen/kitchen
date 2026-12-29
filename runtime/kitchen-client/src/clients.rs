//! What a paired client may name. The runtime's own process may read and write any file its user
//! chose; a client over the network only what the served folder holds, and nothing that is there
//! is written over.

use std::path::{Component, Path, PathBuf};

use kitchen_contract::ContentId;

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

/// What a runtime's clients may name.
pub(crate) struct Confines<'a> {
    pub(crate) folder: &'a Path,
    pub(crate) app: &'a str,
    /// Whether a file of the folder is shared with them ([`crate::Limit`]).
    pub(crate) file: &'a dyn Fn(&Path) -> bool,
    /// Refuse the id of a document, a run and a result they may not name.
    pub(crate) doc: &'a dyn Fn(&str) -> Reply<()>,
    pub(crate) run: &'a dyn Fn(&str) -> Reply<()>,
    pub(crate) result: &'a dyn Fn(&ContentId) -> Reply<()>,
}

impl Confines<'_> {
    fn shared(&self, path: &Path, full: PathBuf) -> Reply<PathBuf> {
        if (self.file)(&full) { Ok(full) } else { Err(refused(path, "is not shared with clients")) }
    }

    fn place(&self, path: &Path) -> Reply<PathBuf> {
        self.shared(path, for_clients(self.folder, self.app, path)?)
    }

    fn new_place(&self, path: &Path) -> Reply<PathBuf> {
        self.shared(path, new_for_clients(self.folder, self.app, path)?)
    }
}

/// A client's `request` with its files where they may be, or why it is refused.
pub(crate) fn confined(may: &Confines, mut request: Request) -> Reply<Request> {
    let (doc, run, result) = (may.doc, may.run, may.result);
    let source = |s: &mut Source| -> Reply<()> {
        match s {
            Source::Path { path, .. } => *path = may.place(path)?,
            Source::Result { id } => result(id)?,
        }
        Ok(())
    };
    match &mut request {
        Request::Run { fillings, .. } => fillings.iter_mut().flat_map(|f| f.values_mut()).try_for_each(source)?,
        Request::Preview { filling, .. } => filling.values_mut().try_for_each(source)?,
        Request::ResultExport { id, path } => {
            result(id)?;
            *path = may.new_place(path)?;
        }
        Request::ResultRead { id }
        | Request::ResultArray { id, .. }
        | Request::ResultRange { id, .. }
        | Request::Lineage { id } => result(id)?,
        Request::RunWatch { run: id } | Request::RunCancel { run: id } => run(id)?,
        // The path checked is the one read: a link changed in between leads nowhere else
        Request::SourceDescribe { path }
        | Request::SourceRange { path, .. }
        | Request::DocOpen { path, .. }
        | Request::SourceView { view: SourceView { path, .. } } => {
            *path = may.place(Path::new(path))?.to_string_lossy().into_owned();
        }
        // May be a name of the app's (an example), so it goes on as it is; the app checks it again
        Request::TableOpen { path, .. } => {
            may.place(Path::new(path))?;
        }
        Request::DocGet { doc: id }
        | Request::DocApply { doc: id, .. }
        | Request::DocUndo { doc: id, .. }
        | Request::DocSave { doc: id }
        | Request::DocClose { doc: id }
        | Request::DocDiscard { doc: id } => doc(id)?,
        Request::Subscribe { watch } => watch.docs.iter().try_for_each(|id| doc(id))?,
        // These name nothing, or an open table by the id the app gave; the app checks the paths of
        // its own calls. `Docs`, `Sources` and `Results` are answered with what a client may name
        Request::Hello { .. }
        | Request::Types
        | Request::Ops { .. }
        | Request::PipelineCheck { .. }
        | Request::Results { .. }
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
        let confined = |folder: &Path, app: &str, request: Request| {
            let may = Confines { folder, app, file: &|_| true, doc: &doc, run: &|_| Ok(()), result: &|_| Ok(()) };
            super::confined(&may, request)
        };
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

    #[test]
    fn a_limit_covers_every_way_to_name_a_file() {
        let dir = folder("limit");
        std::fs::write(dir.join("b.csv"), "y").unwrap();
        let known = ContentId::of_bytes(b"x");
        let gone = || RuntimeError::NotFound("no".into());
        let shared = dir.join("a.csv");
        let may = Confines {
            folder: &dir,
            app: "lucem",
            file: &|path| path == shared,
            doc: &|_| Ok(()),
            run: &|run| if run == "ours" { Ok(()) } else { Err(gone()) },
            result: &|id| if *id == known { Ok(()) } else { Err(gone()) },
        };
        let ask = |request: Request| confined(&may, request).map(|_| ());
        let forbidden = |request: Request| matches!(ask(request), Err(RuntimeError::Forbidden(_)));
        let describe = |path: &str| Request::SourceDescribe { path: path.into() };
        assert_eq!(ask(describe("a.csv")), Ok(()));
        assert!(forbidden(describe("b.csv")) && forbidden(describe("./b.csv")));
        assert!(forbidden(Request::DocOpen { kind: "list".into(), path: "b.csv".into() }));
        let filled = |source: Source| {
            let target = Target::Pipeline { pipeline: Pipeline::new("lucem") };
            let fillings = vec![BTreeMap::from([("t".to_string(), source)])];
            Request::Run { target, fillings, options: BTreeMap::new() }
        };
        let file = Source::Path { path: "b.csv".into(), ty: Type::new("table"), format: Format("csv".into()) };
        assert!(forbidden(filled(file)));
        // Ids of what is not theirs are as if they were not there
        let other = ContentId::of_bytes(b"z");
        assert_eq!(ask(filled(Source::Result { id: known.clone() })), Ok(()));
        assert_eq!(ask(filled(Source::Result { id: other.clone() })), Err(gone()));
        assert_eq!(ask(Request::ResultRead { id: other.clone() }), Err(gone()));
        assert_eq!(ask(Request::Lineage { id: other }), Err(gone()));
        assert_eq!(ask(Request::RunWatch { run: "ours".into() }), Ok(()));
        assert_eq!(ask(Request::RunCancel { run: "theirs".into() }), Err(gone()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
