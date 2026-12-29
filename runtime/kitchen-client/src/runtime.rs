//! [`Runtime`]: anything that answers the calls. The in-process runtime ([`crate::Local`]) is one;
//! a connection to a server (step 4c) is another. View-models, the Python package, a generated
//! page and an agent all speak to a `Runtime`, never to the engine or the store directly.

use std::collections::BTreeMap;
use std::path::Path;

use kitchen_contract::{CONTRACT_VERSION, ContentId, OpSpec, ResultRecord, RunRecord, TypeDescription};

use crate::calls::{
    Answer, Caller, OpsFilter, Request, ResultsFilter, RunState, RuntimeError, Source, SourceView, Target, Viewed,
    Watched,
};
use crate::cancel::Cancel;
use crate::documents::{DocInfo, DocKind, DocState, Method};
use crate::events::Events;

/// What a call gives.
pub type Reply<T> = Result<T, RuntimeError>;

/// Answers the calls of the runtime API. One method, [`Runtime::call`], so any transport can carry
/// it; the others are its typed forms.
pub trait Runtime: Send + Sync {
    /// Answers `request` made by `caller`.
    fn call(&self, caller: &Caller, request: Request) -> Reply<Answer>;

    /// Answers `request` of a paired client (what a server calls): its files stay in the runtime's
    /// folder ([`crate::for_clients`]). A runtime that wraps another passes this on to it.
    fn call_from_client(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call(caller, request)
    }

    /// [`Self::call`], stopped early when `cancel` says so (a view scrolled past). A runtime that
    /// cannot stop answers anyway.
    fn call_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        let _ = cancel;
        self.call(caller, request)
    }

    /// Tells of changes to what `watch` names until the [`Events`] are dropped, starting with one
    /// event per thing watched: where it is now.
    fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        let _ = (caller, watch);
        Err(RuntimeError::Unsupported("this runtime does not tell of changes".into()))
    }

    /// [`Self::call_cancellable`] of a paired client, kept to the runtime's folder as
    /// [`Self::call_from_client`] is.
    fn call_from_client_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        let _ = cancel;
        self.call_from_client(caller, request)
    }

    /// [`Self::subscribe`] of a paired client: it is told only of documents it may name. A runtime
    /// says itself which those are, so one that does not refuses.
    fn subscribe_from_client(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        let _ = (caller, watch);
        Err(RuntimeError::Unsupported("this runtime does not tell clients of changes".into()))
    }

    /// What the runtime can do (`events`, `documents`, …), as it says to `hello`.
    fn capabilities(&self, caller: &Caller) -> Reply<Vec<String>> {
        let hello = Request::Hello { contract: CONTRACT_VERSION.into(), capabilities: Vec::new() };
        match self.call(caller, hello)? {
            Answer::Welcome { capabilities, .. } => Ok(capabilities),
            other => Err(unexpected("hello", &other)),
        }
    }

    /// Every type.
    fn types(&self, caller: &Caller) -> Reply<Vec<TypeDescription>> {
        match self.call(caller, Request::Types)? {
            Answer::Types { types } => Ok(types),
            other => Err(unexpected("types", &other)),
        }
    }

    /// The ops `filter` keeps.
    fn ops(&self, caller: &Caller, filter: OpsFilter) -> Reply<Vec<OpSpec>> {
        match self.call(caller, Request::Ops { filter })? {
            Answer::Ops { ops } => Ok(ops),
            other => Err(unexpected("ops", &other)),
        }
    }

    /// Runs `target` once with `filling`; the run's id.
    fn run(&self, caller: &Caller, target: Target, filling: BTreeMap<String, Source>) -> Reply<String> {
        match self.call(caller, Request::Run { target, fillings: vec![filling], options: BTreeMap::new() })? {
            Answer::Started { runs, .. } => {
                runs.into_iter().next().ok_or_else(|| RuntimeError::Invalid("no run started".into()))
            }
            other => Err(unexpected("run", &other)),
        }
    }

    /// Where run `run` is.
    fn watch(&self, caller: &Caller, run: &str) -> Reply<RunState> {
        match self.call(caller, Request::RunWatch { run: run.into() })? {
            Answer::Run { state } => Ok(state),
            other => Err(unexpected("run.watch", &other)),
        }
    }

    /// Waits for run `run` to end (blocking: off any UI thread); its record.
    fn wait(&self, caller: &Caller, run: &str) -> Reply<RunRecord> {
        loop {
            if let RunState::Ended { record } = self.watch(caller, run)? {
                return Ok(*record);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Stops run `run`.
    fn cancel(&self, caller: &Caller, run: &str) -> Reply<()> {
        self.call(caller, Request::RunCancel { run: run.into() }).map(|_| ())
    }

    /// The results `filter` keeps.
    fn results(&self, caller: &Caller, filter: ResultsFilter) -> Reply<Vec<ResultRecord>> {
        match self.call(caller, Request::Results { filter })? {
            Answer::Results { results } => Ok(results),
            other => Err(unexpected("results", &other)),
        }
    }

    /// A result's bytes.
    fn read(&self, caller: &Caller, id: &ContentId) -> Reply<Vec<u8>> {
        match self.call(caller, Request::ResultRead { id: id.clone() })? {
            Answer::Bytes { bytes } => Ok(bytes),
            other => Err(unexpected("result.read", &other)),
        }
    }

    /// An array of a result kept as a Zarr folder: (element type, shape, chunk shape).
    fn array(&self, caller: &Caller, id: &ContentId, array: &str) -> Reply<(String, Vec<u64>, Vec<u64>)> {
        match self.call(caller, Request::ResultArray { id: id.clone(), array: array.into() })? {
            Answer::Array { dtype, shape, chunks } => Ok((dtype, shape, chunks)),
            other => Err(unexpected("result.array", &other)),
        }
    }

    /// A region of such an array: (element type, its elements little-endian in C order).
    fn range(
        &self,
        caller: &Caller,
        id: &ContentId,
        array: &str,
        start: &[u64],
        size: &[u64],
    ) -> Reply<(String, Vec<u8>)> {
        let request = Request::ResultRange {
            id: id.clone(),
            array: array.into(),
            start: start.to_vec(),
            size: size.to_vec(),
            compression: String::new(),
        };
        match self.call(caller, request)? {
            Answer::Region { dtype, data, .. } => Ok((dtype, data)),
            other => Err(unexpected("result.range", &other)),
        }
    }

    /// Writes a result to `path`, its run record beside it.
    fn export(&self, caller: &Caller, id: &ContentId, path: &Path) -> Reply<()> {
        self.call(caller, Request::ResultExport { id: id.clone(), path: path.to_path_buf() }).map(|_| ())
    }

    /// Opens table `path` (relative to the runtime's folder) with the app's `steps` applied.
    fn open_table(&self, caller: &Caller, path: &str, steps: serde_json::Value) -> Reply<crate::TableInfo> {
        match self.call(caller, Request::TableOpen { path: path.into(), steps })? {
            Answer::Table { info } => Ok(info),
            other => Err(unexpected("table.open", &other)),
        }
    }

    /// `len` rows of open table `table` from `start`, of `columns` (all when empty), after the
    /// screen's `view` (sort, filters; null for none).
    fn table_rows(
        &self,
        caller: &Caller,
        table: &str,
        columns: &[String],
        start: u64,
        len: u64,
        view: serde_json::Value,
    ) -> Reply<crate::TableRows> {
        let request = Request::TableRange {
            table: table.into(),
            columns: columns.to_vec(),
            start,
            len,
            view,
            compression: String::new(),
        };
        match self.call(caller, request)? {
            Answer::Rows { rows } => Ok(rows),
            other => Err(unexpected("table.range", &other)),
        }
    }

    /// Lets open table `table` go.
    fn close_table(&self, caller: &Caller, table: &str) -> Reply<()> {
        self.call(caller, Request::TableClose { table: table.into() }).map(|_| ())
    }

    /// The runs `id` came from, nearest first.
    fn lineage(&self, caller: &Caller, id: &ContentId) -> Reply<Vec<RunRecord>> {
        match self.call(caller, Request::Lineage { id: id.clone() })? {
            Answer::Lineage { runs } => Ok(runs),
            other => Err(unexpected("lineage", &other)),
        }
    }

    /// The app's own calls and its kinds of document, each with its JSON Schemas.
    fn methods(&self, caller: &Caller) -> Reply<(Vec<Method>, Vec<DocKind>)> {
        match self.call(caller, Request::Methods)? {
            Answer::Methods { methods, kinds } => Ok((methods, kinds)),
            other => Err(unexpected("methods", &other)),
        }
    }

    /// Opens the document of `kind` at `path`: the same one for everyone who opens it.
    fn open_doc(&self, caller: &Caller, kind: &str, path: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocOpen { kind: kind.into(), path: path.into() })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.open", &other)),
        }
    }

    /// The documents open now.
    fn docs(&self, caller: &Caller) -> Reply<Vec<DocInfo>> {
        match self.call(caller, Request::Docs)? {
            Answer::Docs { docs } => Ok(docs),
            other => Err(unexpected("docs", &other)),
        }
    }

    /// Where document `doc` is, and what it holds.
    fn get_doc(&self, caller: &Caller, doc: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocGet { doc: doc.into() })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.get", &other)),
        }
    }

    /// Applies `edits` to document `doc` together or not at all; refused with `conflict` unless it
    /// is at `if_revision`, when that is given. Where it is now, and what each edit made.
    fn apply_edits(
        &self,
        caller: &Caller,
        doc: &str,
        edits: Vec<serde_json::Value>,
        if_revision: Option<u64>,
    ) -> Reply<(DocInfo, Vec<serde_json::Value>)> {
        match self.call(caller, Request::DocApply { doc: doc.into(), edits, if_revision })? {
            Answer::Applied { info, made } => Ok((info, made)),
            other => Err(unexpected("doc.apply", &other)),
        }
    }

    /// Takes the last apply on document `doc` back, whoever made it.
    fn undo_doc(&self, caller: &Caller, doc: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocUndo { doc: doc.into(), redo: false })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.undo", &other)),
        }
    }

    /// Puts back what was undone last on document `doc`.
    fn redo_doc(&self, caller: &Caller, doc: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocUndo { doc: doc.into(), redo: true })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.undo", &other)),
        }
    }

    /// Writes document `doc` where it is kept.
    fn save_doc(&self, caller: &Caller, doc: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocSave { doc: doc.into() })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.save", &other)),
        }
    }

    /// Throws document `doc`'s unsaved edits away, everybody's; nothing takes it back.
    fn discard_doc(&self, caller: &Caller, doc: &str) -> Reply<DocState> {
        match self.call(caller, Request::DocDiscard { doc: doc.into() })? {
            Answer::Doc { state } => Ok(state),
            other => Err(unexpected("doc.discard", &other)),
        }
    }

    /// `caller` is done with document `doc`.
    fn close_doc(&self, caller: &Caller, doc: &str) -> Reply<()> {
        self.call(caller, Request::DocClose { doc: doc.into() }).map(|_| ())
    }

    /// What a screen shows of a source, stopped early when `cancel` says so.
    fn view_source(&self, caller: &Caller, view: SourceView, cancel: &Cancel) -> Reply<Viewed> {
        match self.call_cancellable(caller, Request::SourceView { view }, cancel)? {
            Answer::Viewed { reduced, complete, shape, values, blocks, .. } => {
                Ok(Viewed { reduced, complete, shape, values, blocks })
            }
            other => Err(unexpected("source.view", &other)),
        }
    }
}

fn unexpected(call: &str, answer: &Answer) -> RuntimeError {
    RuntimeError::Invalid(format!("{call}: unexpected answer {answer:?}"))
}
