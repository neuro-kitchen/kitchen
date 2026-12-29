//! [`Documents`]: the documents a runtime keeps open.
//!
//! Locks, always taken in this order: a document (held while its kind works: opening, applying,
//! saving), the list of open ones, a document's place (its [`DocInfo`]), the line of changes to
//! tell. Only the first is held for long, and it holds up nobody but that document's callers.

use std::collections::{BTreeMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::Value;

use crate::calls::{Caller, RuntimeError, Watched};
use crate::documents::{Change, DocInfo, DocKind, DocState, Document, Kind};
use crate::events::{EVENTS_WAITING, EventSender, Events};
use crate::feed::{Feed, Reach, Watcher};
use crate::lock;
use crate::runtime::Reply;

/// The open documents of an app's [`Kind`]s: one per kind and path, whoever opens it, with its
/// revision and its subscribers ([standard §6.5](../../../standard/spec/06-runtime-api.md)).
///
/// An app whose own calls work on open documents makes it first (`Arc<Documents>`), keeps a clone
/// in its runner, and gives it to [`crate::Local::with_documents`].
#[derive(Default)]
pub struct Documents {
    kinds: RwLock<BTreeMap<String, Arc<dyn Kind>>>,
    open: Mutex<Open>,
    feed: Arc<Feed>,
}

struct Open {
    /// In every id: the documents of a runtime that was started again have other ids, so one from
    /// before names nothing, never another document.
    tag: u32,
    /// Documents opened so far: the last one's number.
    last: u64,
    held: BTreeMap<String, Held>,
}

impl Default for Open {
    fn default() -> Self {
        // The standard library's own randomness, there on every target
        let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
        Self { tag: random as u32, last: 0, held: BTreeMap::new() }
    }
}

/// An open document, and who has it open (once per open).
struct Held {
    entry: Arc<Entry>,
    callers: Vec<Caller>,
    /// Its kind opened it.
    ready: bool,
}

struct Entry {
    id: String,
    kind: String,
    /// Its file or folder, links followed.
    path: PathBuf,
    /// Whether a paired client may name it.
    for_clients: bool,
    /// `None` while it is opened, and once it was let go.
    document: Mutex<Option<Box<dyn Document>>>,
    place: Mutex<Place>,
}

/// Where a document is, readable while its kind works.
struct Place {
    info: DocInfo,
    /// Who changed it last.
    by: Caller,
    closed: bool,
}

impl Place {
    fn change(&self, (edits, made): Edited) -> Change {
        Change::Doc { info: self.info.clone(), by: self.by.clone(), edits, made, closed: self.closed }
    }
}

/// Edits, and what each made: none for a change that is not an apply.
type Edited = (Vec<Value>, Vec<Value>);

fn not_open(id: &str) -> RuntimeError {
    RuntimeError::NotFound(format!("no open document {id}: open it first (doc.open)"))
}

impl Documents {
    /// Documents of `kinds`, none open.
    pub fn new(kinds: impl IntoIterator<Item = Arc<dyn Kind>>) -> Self {
        let documents = Self::default();
        for kind in kinds {
            documents.add(kind);
        }
        documents
    }

    /// Adds `kind` (replacing one of its name).
    pub fn add(&self, kind: Arc<dyn Kind>) {
        self.kinds.write().unwrap_or_else(|e| e.into_inner()).insert(kind.describe().kind, kind);
    }

    /// The kinds, described.
    pub fn kinds(&self) -> Vec<DocKind> {
        self.kinds.read().unwrap_or_else(|e| e.into_inner()).values().map(|k| k.describe()).collect()
    }

    /// The line the runtime puts its runs' changes in too.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn feed(&self) -> Arc<Feed> {
        self.feed.clone()
    }

    /// Opens the document of `kind` at `path` (absolute, links followed: two spellings of one file
    /// are one document), told to callers as `shown`; `for_clients`: whether a paired client may
    /// name it. One that is open already is given as it is.
    pub fn open(&self, caller: &Caller, kind: &str, path: &Path, shown: &str, for_clients: bool) -> Reply<DocState> {
        let of = {
            let kinds = self.kinds.read().unwrap_or_else(|e| e.into_inner());
            kinds.get(kind).cloned().ok_or_else(|| {
                let known: Vec<&str> = kinds.keys().map(String::as_str).collect();
                RuntimeError::NotFound(format!("no kind of document {kind:?} here (there are: {})", known.join(", ")))
            })?
        };
        loop {
            let mut open = lock(&self.open);
            let same = |h: &&mut Held| h.entry.kind == kind && h.entry.path == path;
            let there = open.held.values_mut().find(same).map(|held| {
                held.callers.push(caller.clone());
                held.entry.clone()
            });
            if let Some(entry) = there {
                drop(open);
                let document = lock(&entry.document);
                match document.as_deref() {
                    Some(document) => return entry.state(document),
                    // Whoever was opening it could not: try again
                    None => continue,
                }
            }
            open.last += 1;
            let id = format!("doc-{:08x}-{}", open.tag, open.last);
            let info = DocInfo { doc: id.clone(), kind: kind.into(), path: shown.into(), ..Default::default() };
            let entry = Arc::new(Entry {
                id: id.clone(),
                kind: kind.into(),
                path: path.to_path_buf(),
                for_clients,
                document: Mutex::new(None),
                place: Mutex::new(Place { info, by: caller.clone(), closed: false }),
            });
            // Whoever opens it meanwhile waits here, and nobody else does
            let mut document = lock(&entry.document);
            open.held.insert(id.clone(), Held { entry: entry.clone(), callers: vec![caller.clone()], ready: false });
            drop(open);

            let opened =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Reply<(Box<dyn Document>, Value)> {
                    let opened = of.open(path)?;
                    let body = opened.body()?;
                    Ok((opened, body))
                }))
                .unwrap_or_else(|_| Err(RuntimeError::Io(format!("{shown}: opening it failed"))));
            let (opened, body) = match opened {
                Ok(opened) => opened,
                Err(e) => {
                    lock(&self.open).held.remove(&id);
                    return Err(e);
                }
            };
            let info = {
                let mut open = lock(&self.open);
                if let Some(held) = open.held.get_mut(&id) {
                    held.ready = true;
                }
                // With the list locked: who watches every document has it as an open one, or is
                // told that it was opened
                self.changed(&entry, &*opened, caller, Edited::default(), 0)
            };
            *document = Some(opened);
            drop(document);
            self.feed.tell();
            return Ok(DocState { info, body });
        }
    }

    /// The documents open now that `reach` sees.
    pub fn docs(&self, reach: Reach) -> Vec<DocInfo> {
        let entries: Vec<Arc<Entry>> = {
            let open = lock(&self.open);
            open.held.values().filter(|h| h.ready && reach.sees(h.entry.for_clients)).map(|h| h.entry.clone()).collect()
        };
        entries.iter().map(|e| lock(&e.place).info.clone()).collect()
    }

    /// Refuses document `id` when `reach` does not see it, as if it were not open.
    pub fn check(&self, id: &str, reach: Reach) -> Reply<()> {
        if reach.sees(self.entry(id)?.for_clients) { Ok(()) } else { Err(not_open(id)) }
    }

    /// Where document `id` is, also while its kind works on it.
    pub fn info(&self, id: &str) -> Reply<DocInfo> {
        Ok(lock(&self.entry(id)?.place).info.clone())
    }

    /// Document `id`'s file or folder: absolute, links followed.
    pub fn path(&self, id: &str) -> Reply<PathBuf> {
        Ok(self.entry(id)?.path.clone())
    }

    /// Where document `id` is, and what it holds.
    pub fn get(&self, id: &str) -> Reply<DocState> {
        let entry = self.entry(id)?;
        let document = lock(&entry.document);
        entry.state(document.as_deref().ok_or_else(|| not_open(id))?)
    }

    /// Applies `edits` to document `id` together or not at all, as made by `caller`; refused with
    /// `conflict` unless it is at `if_revision`, when that is given. Where it is now, and what each
    /// edit made.
    pub fn apply(
        &self,
        caller: &Caller,
        id: &str,
        edits: Vec<Value>,
        if_revision: Option<u64>,
    ) -> Reply<(DocInfo, Vec<Value>)> {
        self.apply_by(caller, Reach::Everything, id, edits, if_revision)
    }

    /// [`Self::apply`], for a caller who may name what `reach` says ([`Document::apply_by`]).
    pub fn apply_by(
        &self,
        caller: &Caller,
        reach: Reach,
        id: &str,
        edits: Vec<Value>,
        if_revision: Option<u64>,
    ) -> Reply<(DocInfo, Vec<Value>)> {
        let entry = self.entry(id)?;
        let mut held = lock(&entry.document);
        let document = held.as_deref_mut().ok_or_else(|| not_open(id))?;
        let now = lock(&entry.place).info.clone();
        if let Some(seen) = if_revision.filter(|seen| *seen != now.revision) {
            return Err(RuntimeError::Conflict(format!(
                "{} is at revision {}, not {seen}: read it again",
                now.path, now.revision
            )));
        }
        if edits.is_empty() {
            return Ok((now, Vec::new()));
        }
        let made = document.apply_by(caller, reach, &edits)?;
        let info = self.changed(&entry, document, caller, (edits, made.clone()), 1);
        drop(held);
        self.feed.tell();
        Ok((info, made))
    }

    /// Takes the last apply on document `id` back, whoever made it, or puts it again (`redo`).
    pub fn undo(&self, caller: &Caller, id: &str, redo: bool) -> Reply<DocState> {
        let entry = self.entry(id)?;
        let mut held = lock(&entry.document);
        let document = held.as_deref_mut().ok_or_else(|| not_open(id))?;
        if !(if redo { document.redo() } else { document.undo() }) {
            return Err(RuntimeError::Invalid(format!("nothing to {}", if redo { "redo" } else { "undo" })));
        }
        let info = self.changed(&entry, document, caller, Edited::default(), 1);
        let body = document.body();
        drop(held);
        self.feed.tell();
        Ok(DocState { info, body: body? })
    }

    /// Writes document `id` where it is kept. One that everybody closed is let go after it.
    pub fn save(&self, caller: &Caller, id: &str) -> Reply<DocState> {
        let entry = self.entry(id)?;
        let mut held = lock(&entry.document);
        let document = held.as_deref_mut().ok_or_else(|| not_open(id))?;
        document.save()?;
        let info = self.changed(&entry, document, caller, Edited::default(), 0);
        let body = document.body();
        drop(held);
        self.feed.tell();
        self.let_go(&entry, caller);
        Ok(DocState { info, body: body? })
    }

    /// Throws document `id`'s unsaved edits away, everybody's: it is what its file holds. Nothing
    /// takes it back. Without unsaved edits nothing happens. One that everybody closed is let go
    /// after it.
    pub fn discard(&self, caller: &Caller, id: &str) -> Reply<DocState> {
        let entry = self.entry(id)?;
        let mut held = lock(&entry.document);
        let document = held.as_deref_mut().ok_or_else(|| not_open(id))?;
        if !document.unsaved() {
            return entry.state(document);
        }
        document.discard()?;
        let info = self.changed(&entry, document, caller, Edited::default(), 1);
        let body = document.body();
        drop(held);
        self.feed.tell();
        self.let_go(&entry, caller);
        Ok(DocState { info, body: body? })
    }

    /// `caller` is done with document `id`. Once everybody who opened it is, it is let go, unless
    /// it has unsaved edits. A caller that did not open it closes it for nobody else.
    pub fn close(&self, caller: &Caller, id: &str) -> Reply<()> {
        let entry = {
            let mut open = lock(&self.open);
            let held = open.held.get_mut(id).ok_or_else(|| not_open(id))?;
            if let Some(at) = held.callers.iter().position(|c| c == caller) {
                held.callers.swap_remove(at);
            }
            held.entry.clone()
        };
        self.let_go(&entry, caller);
        Ok(())
    }

    /// Tells of changes to the documents `watch` names, those that `reach` sees, starting with
    /// where each is now. Runs are the runtime's to tell of.
    pub fn subscribe(&self, watch: Watched, reach: Reach) -> Reply<Events> {
        if !watch.runs.is_empty() {
            return Err(RuntimeError::Unsupported("these are documents: they have no runs".into()));
        }
        let (sender, events) = Events::channel(EVENTS_WAITING);
        self.join(watch, reach, sender)?;
        self.feed.tell();
        Ok(events)
    }

    /// Puts a subscription in line, and its documents' first events; its runs' are the caller's to
    /// put, then [`Feed::tell`].
    pub(crate) fn join(&self, watch: Watched, reach: Reach, sender: EventSender) -> Reply<Arc<Watcher>> {
        let open = lock(&self.open);
        let seen = |h: &&Held| h.ready && reach.sees(h.entry.for_clients);
        if let Some(id) = watch.docs.iter().find(|id| open.held.get(*id).filter(seen).is_none()) {
            return Err(not_open(id));
        }
        let entries: Vec<Arc<Entry>> = open
            .held
            .values()
            .filter(seen)
            .filter(|h| watch.all_docs || watch.docs.contains(&h.entry.id))
            .map(|h| h.entry.clone())
            .collect();
        let awaited: HashSet<String> = entries.iter().map(|e| e.id.clone()).chain(watch.runs.clone()).collect();
        let watcher = Watcher::new(watch, reach, awaited, sender);
        // With the list locked: a document opened after this is told as opened
        self.feed.join(watcher.clone());
        drop(open);
        for entry in entries {
            let place = lock(&entry.place);
            self.feed.first(&watcher, place.change(Edited::default()));
        }
        Ok(watcher)
    }

    fn entry(&self, id: &str) -> Reply<Arc<Entry>> {
        lock(&self.open).held.get(id).map(|h| h.entry.clone()).ok_or_else(|| not_open(id))
    }

    /// Notes where `document` is after a change by `by` (`steps`: revisions it made), and puts the
    /// change in line.
    fn changed(&self, entry: &Entry, document: &dyn Document, by: &Caller, edited: Edited, steps: u64) -> DocInfo {
        let (unsaved, (can_undo, can_redo)) = (document.unsaved(), document.history());
        let mut place = lock(&entry.place);
        place.by = by.clone();
        place.info.revision += steps;
        place.info.unsaved = unsaved;
        place.info.can_undo = can_undo;
        place.info.can_redo = can_redo;
        self.feed.change(place.change(edited), entry.for_clients);
        place.info.clone()
    }

    /// Lets `entry` go if everybody closed it and it has no unsaved edits.
    fn let_go(&self, entry: &Entry, by: &Caller) {
        // Asked first without its document's lock: a close need not wait for somebody else's save
        if lock(&self.open).held.get(&entry.id).is_none_or(|h| !h.callers.is_empty()) {
            return;
        }
        let gone = {
            let mut document = lock(&entry.document);
            let mut open = lock(&self.open);
            let mut place = lock(&entry.place);
            if place.info.unsaved || open.held.get(&entry.id).is_none_or(|h| !h.callers.is_empty()) {
                return;
            }
            open.held.remove(&entry.id);
            place.by = by.clone();
            place.closed = true;
            self.feed.change(place.change(Edited::default()), entry.for_clients);
            document.take()
        };
        // Its kind may take its time to let it go: no lock is held
        drop(gone);
        self.feed.tell();
    }
}

impl Entry {
    fn state(&self, document: &dyn Document) -> Reply<DocState> {
        Ok(DocState { info: lock(&self.place).info.clone(), body: document.body()? })
    }
}
