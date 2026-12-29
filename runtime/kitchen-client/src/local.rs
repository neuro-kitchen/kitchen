//! The in-process runtime: what an app's own view-models call, with no encoding and no network.
//!
//! - **Ops** come from the app's [`Catalog`]: its own, the shared ones, its tools', its folders'
//!   scripts and recipes; another app's are not in it (decision 0016).
//! - **Runs** go to a pool of compute workers apart from the caller's thread, so a long run never
//!   delays a small call (decision 0017); `run.watch` reads where each is, `run.cancel` stops one
//!   between pieces.
//! - **What runs** is the app's [`Runner`] (its engine over its domain, a tool): the runtime hands
//!   it the inputs as paths and a folder for its outputs, then keeps the outputs in the store
//!   (by reference), writes the run record, and recognizes an identical run by its run key and
//!   reuses its outputs (never for an op with effects, or a cancelled run's).
//! - **Results, lineage, export** are the store's ([`Workspace`]).
//! - **Documents** are kept by [`Documents`], of the kinds given with [`Local::with_kind`];
//!   changes to them and to the runs are told to subscribers ([`Runtime::subscribe`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use kitchen_contract::{
    CONTRACT_VERSION, Catalog, ContentId, Format, OpRef, OpSpec, ParamValue, RunKey, RunRecord, RunStatus, Type,
    check_params, types,
};
use kitchen_store::Workspace;

use crate::calls::{
    Answer, Caller, OpsFilter, Overview, PreviewOutput, Request, ResultsFilter, RunState, RuntimeError, Source,
    SourceEntry, SourceView, Target, Viewed, Watched,
};
use crate::cancel::Cancel;
use crate::clients::{Confines, confined, for_clients, inside, resolve};
use crate::documents::{Change, Kind, Method};
use crate::events::{EVENTS_WAITING, Events};
use crate::feed::{Feed, Reach};
use crate::host::Documents;
use crate::limit::{Limit, Limited};
use crate::lock;
use crate::runs::Entry;
use crate::runtime::{Reply, Runtime};
use crate::started::{AppRun, Made, Task, Told, guarded};
use crate::views::{TellOverview, check_compression, check_shape, check_view};

/// One run, as the runtime hands it to the app's [`Runner`].
#[derive(Clone, Debug)]
pub struct Job {
    /// Its id.
    pub run: String,
    /// What runs.
    pub target: Target,
    /// For an op: every parameter, checked, defaults filled.
    pub params: BTreeMap<String, ParamValue>,
    /// Source name → the file or folder that fills it.
    pub inputs: BTreeMap<String, PathBuf>,
    /// An empty folder for its outputs.
    pub out_dir: PathBuf,
    /// Run options (device, piece size, threads).
    pub options: BTreeMap<String, serde_json::Value>,
}

/// An output a run wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Produced {
    /// Its port (an op's) or its name (a pipeline's output).
    pub name: String,
    /// The file or folder, inside the job's `out_dir`.
    pub path: PathBuf,
    /// Its type.
    pub ty: Type,
    /// Its format.
    pub format: Format,
}

/// What actually runs a job: the app's engine over its domain, or a tool. Called on a compute
/// worker; `progress(done, pieces)` after each piece; `cancel` checked between pieces.
pub trait Runner: Send + Sync {
    /// Runs `job`; what it wrote.
    fn run(&self, job: &Job, cancel: &Cancel, progress: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String>;

    /// What `folder` holds that the app reads (`sources`): paths relative to it.
    fn sources(&self, folder: &Path) -> Result<Vec<SourceEntry>, RuntimeError> {
        let _ = folder;
        Ok(Vec::new())
    }

    /// The app's description of the source at `path` (`source.describe`).
    fn describe(&self, path: &Path) -> Result<serde_json::Value, RuntimeError> {
        let _ = path;
        Err(RuntimeError::Unsupported("this app does not describe its sources".into()))
    }

    /// A region of one of the source's arrays (`source.range`): its element type and elements,
    /// little-endian, in C order.
    fn source_range(
        &self,
        path: &Path,
        array: &str,
        start: &[u64],
        size: &[u64],
    ) -> Result<(String, Vec<u8>), RuntimeError> {
        let _ = (path, array, start, size);
        Err(RuntimeError::Unsupported("this app does not read its sources by range".into()))
    }

    /// `target` on one piece of its sources (`inputs`: source name → file or folder), not stored.
    fn preview(
        &self,
        target: &Target,
        inputs: &BTreeMap<String, PathBuf>,
        start: &[u64],
        size: &[u64],
        options: &BTreeMap<String, serde_json::Value>,
    ) -> Result<Vec<PreviewOutput>, RuntimeError> {
        let _ = (target, inputs, start, size, options);
        Err(RuntimeError::Unsupported("this app does not preview".into()))
    }

    /// [`Self::preview`], stopped early when `cancel` says so (the caller looks elsewhere). An app
    /// that cannot stop answers anyway.
    fn preview_cancellable(
        &self,
        target: &Target,
        inputs: &BTreeMap<String, PathBuf>,
        start: &[u64],
        size: &[u64],
        options: &BTreeMap<String, serde_json::Value>,
        cancel: &Cancel,
    ) -> Result<Vec<PreviewOutput>, RuntimeError> {
        let _ = cancel;
        self.preview(target, inputs, start, size, options)
    }

    /// Whether the app has [`Self::source_view`]: told as the capability `views`.
    fn views(&self) -> bool {
        false
    }

    /// What a screen `view.width` columns wide shows of the source at `path` (`source.view`): the
    /// samples when they are few, else the least and greatest per column. Looks at `cancel`
    /// between pieces: the caller may have scrolled past.
    fn source_view(&self, path: &Path, view: &SourceView, cancel: &Cancel) -> Result<Viewed, RuntimeError> {
        let _ = (path, view, cancel);
        Err(RuntimeError::Unsupported("this app does not draw views of its sources".into()))
    }

    /// Tells `tell` how far the overview of the source at `path` is: before this returns, then as
    /// parts of it are built, until it is whole or `tell` says that nobody listens. From the thread
    /// that builds, never by looking again and again. A stored signal's is begun by this.
    fn watch_overview(&self, path: &Path, overview: &Overview, tell: TellOverview) -> Result<(), RuntimeError> {
        let _ = (path, overview, tell);
        Err(RuntimeError::Unsupported("this app builds no overviews of its sources".into()))
    }

    /// The app's own calls ([`Self::app_call`]), described (`methods`). A caller that may only read
    /// makes those that say they change nothing, and none that is not here.
    fn methods(&self) -> Vec<Method> {
        Vec::new()
    }

    /// Where the table named `path` in `table.open` is. Inside the folder, unless the app says
    /// otherwise (names that are not files; a desktop app opening any file its user chose).
    fn table_path(&self, folder: &Path, path: &str) -> Result<PathBuf, RuntimeError> {
        inside(folder, Path::new(path))
    }

    /// Opens table `path` (as [`Self::table_path`] gave it) with the app's `steps` (`table.open`).
    fn table_open(
        &self,
        folder: &Path,
        path: &Path,
        steps: serde_json::Value,
    ) -> Result<crate::TableInfo, RuntimeError> {
        let _ = (folder, path, steps);
        Err(RuntimeError::Unsupported("this app does not open tables".into()))
    }

    /// Rows of open table `table` (`table.range`): (rows in the view, Arrow IPC bytes).
    fn table_range(
        &self,
        table: &str,
        columns: &[String],
        start: u64,
        len: u64,
        view: &serde_json::Value,
    ) -> Result<(u64, Vec<u8>), RuntimeError> {
        let _ = (columns, start, len, view);
        Err(RuntimeError::NotFound(format!("no open table {table}")))
    }

    /// Lets open table `table` go (`table.close`).
    fn table_close(&self, table: &str) -> Result<(), RuntimeError> {
        let _ = table;
        Ok(())
    }

    /// [`Self::app_call`], knowing who asks: `reach` is [`Reach::Clients`] for a paired client. An
    /// app whose calls take paths or documents' ids answers this one, and for a client refuses a
    /// path [`crate::for_clients`] refuses and an id [`Documents::check`] refuses.
    fn app_call_by(
        &self,
        caller: &Caller,
        reach: Reach,
        folder: &Path,
        method: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, RuntimeError> {
        let _ = (caller, reach);
        self.app_call(folder, method, body)
    }

    /// One of the app's own calls (`app.call`). The runtime does not read `body`: paths in it, also
    /// a paired client's, are not checked, so the app checks them with [`crate::for_clients`]
    /// ([`Self::app_call_by`] says when it is a client that asks).
    fn app_call(
        &self,
        folder: &Path,
        method: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, RuntimeError> {
        let _ = (folder, body);
        Err(RuntimeError::Unsupported(format!("this app has no call {method}")))
    }

    /// Whether the app's call `method` starts a run ([`Self::app_start`] answers it then, never
    /// [`Self::app_call_by`]): as [`Self::methods`] says.
    fn starts_run(&self, method: &str) -> bool {
        self.methods().iter().any(|m| m.name == method && m.starts_run)
    }

    /// One of the app's own calls that take long ([`Method::starts_run`]): checks `body` and
    /// refuses it now, or gives the run that does it, which is queued with the others. Paths and
    /// documents are the app's to check, as in [`Self::app_call_by`].
    fn app_start(
        &self,
        caller: &Caller,
        reach: Reach,
        folder: &Path,
        method: &str,
        body: serde_json::Value,
    ) -> Result<AppRun, RuntimeError> {
        let _ = (caller, reach, folder, body);
        Err(RuntimeError::Unsupported(format!("this app has no call {method} that starts a run")))
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// The in-process runtime of one app.
pub struct Local {
    app: String,
    /// The folder it runs for: its sources, and its store in `.<app>/`.
    folder: PathBuf,
    catalog: RwLock<Catalog>,
    store: Workspace,
    runner: Arc<dyn Runner>,
    pub(crate) runs: Arc<Mutex<HashMap<String, Entry>>>,
    work: Mutex<Sender<Work>>,
    next: AtomicU64,
    documents: Arc<Documents>,
    /// The changes to tell: the documents' and the runs'.
    pub(crate) feed: Arc<Feed>,
    /// What of the folder paired clients may name; none given: all of it.
    limit: OnceLock<Limited>,
}

/// The largest region a `result.range` answers: below the wire's frame limit, so one answer is
/// one frame on every transport.
pub const MAX_REGION_BYTES: usize = 48 << 20;

impl Local {
    /// The runtime of `app` (`dspk`) with its `catalog`, its store in `folder`'s workspace
    /// (`.<app>/`), `runner` for what runs, and `workers` compute threads (at least one).
    pub fn new(
        app: &str,
        catalog: Catalog,
        folder: &std::path::Path,
        runner: Arc<dyn Runner>,
        workers: usize,
    ) -> Result<Self, RuntimeError> {
        let store = Workspace::open(folder, app).map_err(|e| RuntimeError::Io(e.to_string()))?;
        let (tx, rx) = channel::<Work>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..workers.max(1) {
            let rx: Arc<Mutex<Receiver<Work>>> = rx.clone();
            std::thread::Builder::new()
                .name(format!("kitchen-runtime-{i}"))
                .spawn(move || {
                    loop {
                        let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        match job {
                            Ok(work) => work(),
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
        }
        let folder = folder.canonicalize().map_err(|e| RuntimeError::Io(format!("{}: {e}", folder.display())))?;
        let documents = Arc::new(Documents::default());
        let feed = documents.feed();
        Ok(Self {
            app: app.into(),
            folder,
            catalog: RwLock::new(catalog),
            store,
            runner,
            runs: Arc::new(Mutex::new(HashMap::new())),
            work: Mutex::new(tx),
            next: AtomicU64::new(1),
            documents,
            feed,
            limit: OnceLock::new(),
        })
    }

    /// With `kind` among the documents it opens.
    pub fn with_kind(self, kind: Arc<dyn Kind>) -> Self {
        self.documents.add(kind);
        self
    }

    /// With `documents`, which the app made and holds too (its runner finds one by its id), in place
    /// of its own: kinds given with [`Self::with_kind`] before this are left behind.
    pub fn with_documents(mut self, documents: Arc<Documents>) -> Self {
        self.feed = documents.feed();
        self.documents = documents;
        self
    }

    /// Shares only the files `limit` lets through with paired clients, not the whole folder. They
    /// are told only of those files' documents, and of the runs they start and what those make.
    /// Given before a client is let in; the runtime's own program may still name everything.
    ///
    /// # Errors
    ///
    /// `conflict` when there is one already.
    pub fn limit_clients(&self, limit: Limit) -> Reply<()> {
        let given = self.limit.set(Limited::new(limit));
        given.map_err(|_| RuntimeError::Conflict("what clients may name is limited already".into()))
    }

    /// The open documents, for what the runtime API does not say.
    pub fn documents(&self) -> &Arc<Documents> {
        &self.documents
    }

    /// Where result `id` is kept, a Zarr folder. Not re-identified (a range read is a tile, not a
    /// check of the whole result; `result.read` and lineage check it).
    fn folder_of(&self, id: &ContentId) -> Result<std::path::PathBuf, RuntimeError> {
        let kept = self.store.result(id).map_err(|e| RuntimeError::NotFound(e.to_string()))?;
        if !kept.path.is_dir() {
            return Err(RuntimeError::Invalid(format!("{} is a file: read it whole (result.read)", id.short())));
        }
        Ok(kept.path)
    }

    /// The store, for what the runtime API does not say (an app's own views of it).
    pub fn store(&self) -> &Workspace {
        &self.store
    }

    /// Adds or replaces an op description (a script checked, a recipe saved).
    pub fn add_op(&self, spec: OpSpec) -> Result<(), RuntimeError> {
        self.catalog.write().unwrap_or_else(|e| e.into_inner()).add(spec).map_err(RuntimeError::Invalid)
    }

    fn ops(&self, filter: &OpsFilter) -> Vec<OpSpec> {
        let catalog = self.catalog.read().unwrap_or_else(|e| e.into_inner());
        let mut ops: Vec<&OpSpec> = match &filter.fillable_by {
            Some(offers) => catalog.fillable_by(offers),
            None => catalog.all().collect(),
        };
        if let Some(t) = &filter.input {
            ops.retain(|o| o.inputs.iter().any(|p| t.feeds(&p.ty)));
        }
        if let Some(f) = &filter.family {
            ops.retain(|o| &o.family == f);
        }
        if let Some(q) = &filter.search {
            let found: Vec<String> = catalog.search(q).iter().map(|o| o.id.clone()).collect();
            ops.retain(|o| found.contains(&o.id));
        }
        ops.into_iter().cloned().collect()
    }

    fn results(&self, filter: &ResultsFilter) -> Reply<Vec<kitchen_contract::ResultRecord>> {
        let io = |e: kitchen_store::StoreError| RuntimeError::Io(e.to_string());
        let mut kept: Vec<kitchen_contract::ResultRecord> =
            self.store.results().map_err(io)?.into_iter().map(|k| k.record).collect();
        if let Some(from) = &filter.from {
            let made = self.store.made_from(from).map_err(io)?;
            kept.retain(|r| made.contains(&r.id));
        }
        if let Some(t) = &filter.ty {
            kept.retain(|r| &r.ty == t);
        }
        if let Some(run) = &filter.run {
            kept.retain(|r| r.run.as_deref() == Some(run.as_str()));
        }
        if let Some(op) = &filter.op {
            let runs = self.store.runs().map_err(io)?;
            kept.retain(|r| r.run.as_ref().is_some_and(|id| runs.iter().any(|x| &x.run == id && &x.op.id == op)));
        }
        kept.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(kept)
    }

    /// The op (or pipeline) a target names, its version key, its parameters checked, and whether
    /// it acts outside the store.
    fn resolve(&self, target: &Target) -> Reply<(OpRef, BTreeMap<String, ParamValue>, bool)> {
        match target {
            Target::Op { op, params } => {
                let catalog = self.catalog.read().unwrap_or_else(|e| e.into_inner());
                let spec = catalog.get(op).ok_or_else(|| {
                    RuntimeError::NotFound(format!(
                        "no op {op:?} in {} (another app's op runs in a chain, on the orchestrator)",
                        self.app
                    ))
                })?;
                if !spec.available {
                    return Err(RuntimeError::Invalid(format!(
                        "{op} cannot run here: {}",
                        spec.unavailable.clone().unwrap_or_default()
                    )));
                }
                let params = check_params(&spec.params, params)
                    .map_err(|p| RuntimeError::Invalid(format!("{op}: {}", p.join("; "))))?;
                Ok((OpRef { id: op.clone(), version: spec.version_key() }, params, spec.effects))
            }
            Target::Pipeline { pipeline } => {
                let catalog = self.catalog.read().unwrap_or_else(|e| e.into_inner());
                let version = pipeline.version_key(&catalog).map_err(|p| {
                    RuntimeError::Invalid(p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; "))
                })?;
                let effects = pipeline.nodes.values().any(|n| catalog.get(&n.op).is_some_and(|s| s.effects));
                Ok((OpRef { id: "pipeline".into(), version }, BTreeMap::new(), effects))
            }
        }
    }

    /// The id and the path of each source of a filling (a path is kept as a source result).
    fn inputs(
        &self,
        filling: &BTreeMap<String, Source>,
    ) -> Reply<(BTreeMap<String, ContentId>, BTreeMap<String, PathBuf>)> {
        let mut ids = BTreeMap::new();
        let mut paths = BTreeMap::new();
        for (name, source) in filling {
            let (id, path) = match source {
                Source::Result { id } => {
                    (id.clone(), self.store.locate(id).map_err(|e| RuntimeError::NotFound(e.to_string()))?)
                }
                Source::Path { path, ty, format } => {
                    let kept = self
                        .store
                        .keep(path, ty.clone(), format.clone(), None, false)
                        .map_err(|e| RuntimeError::Io(e.to_string()))?;
                    (kept.record.id, kept.path)
                }
            };
            ids.insert(name.clone(), id);
            paths.insert(name.clone(), path);
        }
        Ok((ids, paths))
    }

    fn start(
        &self,
        caller: &Caller,
        target: Target,
        filling: BTreeMap<String, Source>,
        options: BTreeMap<String, serde_json::Value>,
    ) -> Reply<String> {
        let (op, params, effects) = self.resolve(&target)?;
        let (input_ids, input_paths) = self.inputs(&filling)?;
        let run_key = RunKey::of(&op.id, &op.version, &params, &input_ids);
        let run = self.new_run();

        // An identical run already done: its outputs stand in (decision 0016: never with effects)
        if !effects {
            let done = self.store.runs().map_err(|e| RuntimeError::Io(e.to_string()))?;
            if let Some(earlier) = done.into_iter().find(|r| r.run_key == run_key && r.reusable(false)) {
                let mut record = earlier.clone();
                record.run = run.clone();
                record.by = caller.by.clone();
                record.via = caller.via.clone();
                record.started = jiff::Timestamp::now().to_string();
                record.ended = Some(record.started.clone());
                record.metrics = [("reused".to_string(), serde_json::json!(earlier.run))].into();
                self.store.record_run(&record).map_err(|e| RuntimeError::Io(e.to_string()))?;
                self.runs.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    run.clone(),
                    Entry::new(&record, RunState::Ended { record: Box::new(record.clone()) }, Cancel::default()),
                );
                return Ok(run);
            }
        }

        let out_dir = self.store.root().join("outputs").join(&run);
        std::fs::create_dir_all(&out_dir).map_err(|e| RuntimeError::Io(format!("{}: {e}", out_dir.display())))?;
        let job = Job {
            run: run.clone(),
            target,
            params: params.clone(),
            inputs: input_paths,
            out_dir,
            options: options.clone(),
        };
        let mut record = self.record(caller, run, op, params, run_key);
        record.inputs = input_ids;
        record.environment.insert("options".into(), serde_json::json!(options));
        let runner = self.runner.clone();
        let task: Task = Box::new(move |cancel, tell| {
            runner.run(&job, cancel, &mut |done, pieces| tell(Told::Pieces { done, pieces })).map(Made::from)
        });
        self.queue(record, task)
    }

    /// Queues the run one of the app's calls starts; its id. Each call is a run of its own: what an
    /// app's call reads is not known here, so an earlier one never stands in.
    fn start_app(&self, caller: &Caller, reach: Reach, method: &str, body: serde_json::Value) -> Reply<String> {
        let AppRun { params, task } = self.runner.app_start(caller, reach, &self.folder, method, body)?;
        let op = OpRef { id: method.into(), version: CONTRACT_VERSION.into() };
        let run = self.new_run();
        let run_key = RunKey::from_fields(&serde_json::json!({ "app": self.app, "call": method, "run": run }));
        self.queue(self.record(caller, run, op, params, run_key), task)
    }

    fn new_run(&self) -> String {
        format!("run-{}-{}", jiff::Timestamp::now().as_millisecond(), self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// The record of a run that has not begun.
    fn record(
        &self,
        caller: &Caller,
        run: String,
        op: OpRef,
        params: BTreeMap<String, ParamValue>,
        run_key: RunKey,
    ) -> RunRecord {
        RunRecord {
            contract: CONTRACT_VERSION.into(),
            run,
            op,
            params,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
            by: caller.by.clone(),
            via: caller.via.clone(),
            started: String::new(),
            ended: None,
            status: RunStatus::Succeeded,
            environment: [("app".to_string(), serde_json::json!(self.app))].into(),
            metrics: BTreeMap::new(),
            run_key,
        }
    }

    /// Hands `task` to the compute workers as the run of `record`; its id.
    fn queue(&self, record: RunRecord, task: Task) -> Reply<String> {
        let (run, cancel) = (record.run.clone(), Cancel::default());
        lock(&self.runs).insert(run.clone(), Entry::new(&record, RunState::Queued, cancel.clone()));
        let (runs, store, feed) = (self.runs.clone(), self.store.clone(), self.feed.clone());
        let work: Work = Box::new(move || execute(task, record, cancel, runs, store, feed));
        self.work
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(work)
            .map_err(|_| RuntimeError::Io("the compute workers stopped".into()))?;
        Ok(run)
    }
}

/// Does one run's `task` on a compute worker, then keeps its outputs and writes its record. One
/// cancelled while it waited is not begun.
fn execute(
    task: Task,
    mut record: RunRecord,
    cancel: Cancel,
    runs: Arc<Mutex<HashMap<String, Entry>>>,
    store: Workspace,
    feed: Arc<Feed>,
) {
    let run = record.run.clone();
    let set = |state: RunState| {
        if let Some(e) = lock(&runs).get_mut(&run) {
            e.state = state.clone();
            // In line while the runs are locked, so in order
            feed.change(Change::Run { run: run.clone(), state }, true);
        }
        feed.tell();
    };
    record.started = jiff::Timestamp::now().to_string();
    let started = std::time::Instant::now();
    let result = if cancel.is_cancelled() {
        Err("stopped before it began".to_string())
    } else {
        set(RunState::Running { done: 0, pieces: 0 });
        guarded(|| {
            task(&cancel, &mut |told| match told {
                Told::Pieces { done, pieces } => set(RunState::Running { done, pieces }),
                told => {
                    if let Some(e) = lock(&runs).get_mut(&run) {
                        e.tell(told);
                        feed.change(Change::Run { run: run.clone(), state: e.state.clone() }, false);
                    }
                    feed.tell();
                }
            })
        })
    };
    let cancelled = cancel.is_cancelled();
    match result {
        Ok(made) => {
            record.metrics = made.metrics;
            for p in made.outputs {
                match store.keep(&p.path, p.ty, p.format, Some(run.clone()), cancelled) {
                    Ok(kept) => {
                        record.outputs.insert(p.name, kept.record.id);
                    }
                    Err(e) => {
                        record.status = RunStatus::Failed { why: format!("keeping {}: {e}", p.name) };
                    }
                }
            }
            if cancelled {
                record.status = RunStatus::Cancelled;
            }
        }
        Err(why) => record.status = if cancelled { RunStatus::Cancelled } else { RunStatus::Failed { why } },
    }
    record.ended = Some(jiff::Timestamp::now().to_string());
    record.metrics.insert("seconds".into(), serde_json::json!(started.elapsed().as_secs_f64()));
    if let Err(e) = store.record_run(&record) {
        record.status = RunStatus::Failed { why: format!("recording the run: {e}") };
    }
    set(RunState::Ended { record: Box::new(record) });
}

impl Local {
    /// A client's request, naming only files and documents it may.
    fn confined(&self, request: Request) -> Reply<Request> {
        let limit = self.limit.get();
        let result = |id: &ContentId| match limit {
            Some(limit) if !self.made_for(limit, id) => {
                Err(RuntimeError::NotFound(format!("no result {}", id.short())))
            }
            _ => Ok(()),
        };
        let may = Confines {
            folder: &self.folder,
            app: &self.app,
            file: &|path| limit.is_none_or(|l| l.lets(path)),
            doc: &|id| self.documents.check(id, Reach::Clients),
            run: &|run| self.check_run(run),
            result: &result,
        };
        confined(&may, request)
    }

    /// Whether a client may name run `run`.
    fn check_run(&self, run: &str) -> Reply<()> {
        match self.limit.get() {
            Some(limit) if !limit.has(run) => Err(RuntimeError::NotFound(format!("no run {run}"))),
            _ => Ok(()),
        }
    }

    /// Whether a run a client started has the output `id`.
    fn made_for(&self, limit: &Limited, id: &ContentId) -> bool {
        let runs = lock(&self.runs);
        limit.runs().iter().filter_map(|run| runs.get(run)).any(|entry| match &entry.state {
            RunState::Ended { record } => record.outputs.values().any(|output| output == id),
            _ => false,
        })
    }

    /// `answer` as a client is told it: what it may name. `starts`: it says which run started.
    fn told_a_client(&self, mut answer: Answer, starts: bool) -> Answer {
        let Some(limit) = self.limit.get() else { return answer };
        match &mut answer {
            Answer::Started { runs, .. } => runs.iter().for_each(|run| limit.started(run)),
            Answer::AppAnswer { body } if starts => {
                body.get("run").and_then(serde_json::Value::as_str).into_iter().for_each(|run| limit.started(run));
            }
            Answer::Sources { sources } => {
                sources.retain(|s| resolve(&self.folder.join(&s.path)).is_some_and(|path| limit.lets(&path)));
            }
            Answer::Results { results } => results.retain(|r| self.made_for(limit, &r.id)),
            _ => {}
        }
        answer
    }

    /// A document's file: a relative path is in the runtime's folder, an absolute one where the
    /// app's user chose. As callers are told it, and whether a paired client may name it.
    fn open_doc_at(&self, caller: &Caller, kind: &str, path: &str) -> Reply<Answer> {
        let path = Path::new(path);
        let path = if path.is_absolute() {
            resolve(path).ok_or_else(|| RuntimeError::Invalid(format!("{} leads nowhere", path.display())))?
        } else {
            inside(&self.folder, path)?
        };
        let shown = path.strip_prefix(&self.folder).unwrap_or(&path).to_string_lossy();
        // The folder itself, as it is asked for
        let shown = if shown.is_empty() { ".".into() } else { shown };
        let shared = self.limit.get().is_none_or(|l| l.lets(&path));
        let for_clients = shared && for_clients(&self.folder, &self.app, &path).is_ok();
        Ok(Answer::Doc { state: self.documents.open(caller, kind, &path, &shown, for_clients)? })
    }

    fn view(&self, view: SourceView, cancel: &Cancel) -> Reply<Answer> {
        check_compression(&view.compression)?;
        check_view(&view)?;
        let path = inside(&self.folder, Path::new(&view.path))?;
        let viewed = self.runner.source_view(&path, &view, cancel)?;
        check_shape(&view, &viewed)?;
        let Viewed { reduced, complete, shape, values, blocks } = viewed;
        Ok(Answer::Viewed { reduced, complete, shape, values, compression: view.compression, blocks })
    }

    fn watch_changes(&self, mut watch: Watched, reach: Reach) -> Reply<Events> {
        if watch.docs.is_empty() && watch.runs.is_empty() && !watch.all_docs && watch.overviews.is_empty() {
            return Err(RuntimeError::Invalid("a subscription names documents, runs or overviews".into()));
        }
        let overviews: Vec<(PathBuf, Overview)> = std::mem::take(&mut watch.overviews)
            .into_iter()
            .map(|overview| {
                let path = Path::new(&overview.path);
                let path = match reach {
                    Reach::Everything => inside(&self.folder, path)?,
                    Reach::Clients => for_clients(&self.folder, &self.app, path)?,
                };
                if reach == Reach::Clients && self.limit.get().is_some_and(|l| !l.lets(&path)) {
                    return Err(RuntimeError::Forbidden(format!("{} is not shared with clients", overview.path)));
                }
                Ok((path, overview))
            })
            .collect::<Reply<_>>()?;
        let mut named = HashSet::new();
        watch.runs.retain(|run| named.insert(run.clone()));
        let runs = watch.runs.clone();
        if reach == Reach::Clients {
            runs.iter().try_for_each(|run| self.check_run(run))?;
        }
        // Refused before anything begins when one of them is not there
        let known: Vec<RunState> = runs.iter().map(|run| self.run_state(run)).collect::<Reply<_>>()?;
        let (sender, events) = Events::channel(EVENTS_WAITING);
        let watcher = self.documents.join(watch, reach, sender)?;
        for (run, known) in runs.into_iter().zip(known) {
            let entries = lock(&self.runs);
            let state = entries.get(&run).map_or(known, |e| e.state.clone());
            self.feed.first(&watcher, Change::Run { run, state });
        }
        self.feed.tell();
        for (of, (path, overview)) in (0..).zip(&overviews) {
            // Held weakly: the app may keep this long after the subscriber left
            let watcher = Arc::downgrade(&watcher);
            let tell: TellOverview = Box::new(move |state| {
                watcher.upgrade().is_some_and(|watcher| watcher.tell(Change::Overview { of, state }))
            });
            self.runner.watch_overview(path, overview, tell)?;
        }
        Ok(events)
    }
}

impl Runtime for Local {
    fn call(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.answer(caller, request, Reach::Everything, &Cancel::default())
    }

    fn call_from_client(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call_from_client_cancellable(caller, request, &Cancel::default())
    }

    fn call_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        self.answer(caller, request, Reach::Everything, cancel)
    }

    fn call_from_client_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        let starts = matches!(&request, Request::AppCall { method, .. } if self.runner.starts_run(method));
        let answer = self.answer(caller, self.confined(request)?, Reach::Clients, cancel)?;
        Ok(self.told_a_client(answer, starts))
    }

    fn subscribe(&self, _: &Caller, watch: Watched) -> Reply<Events> {
        self.watch_changes(watch, Reach::Everything)
    }

    fn subscribe_from_client(&self, _: &Caller, watch: Watched) -> Reply<Events> {
        self.watch_changes(watch, Reach::Clients)
    }
}

impl Local {
    fn answer(&self, caller: &Caller, request: Request, reach: Reach, cancel: &Cancel) -> Reply<Answer> {
        let io = |e: kitchen_store::StoreError| RuntimeError::Io(e.to_string());
        match request {
            Request::Hello { contract, .. } => {
                let major = |v: &str| v.split('.').next().unwrap_or("").to_string();
                if major(&contract) != major(CONTRACT_VERSION) {
                    return Err(RuntimeError::Unsupported(format!(
                        "contract {contract}; this runtime speaks {CONTRACT_VERSION}"
                    )));
                }
                let mut capabilities = vec!["recipes", "batches", "lineage", "events"];
                let has = [
                    ("documents", !self.documents.kinds().is_empty()),
                    ("methods", !self.runner.methods().is_empty()),
                    ("views", self.runner.views()),
                ];
                capabilities.extend(has.into_iter().filter(|(_, has)| *has).map(|(name, _)| name));
                Ok(Answer::Welcome {
                    contract: CONTRACT_VERSION.into(),
                    capabilities: capabilities.into_iter().map(String::from).collect(),
                    apps: vec![self.app.clone()],
                })
            }
            Request::Types => {
                let catalog = self.catalog.read().unwrap_or_else(|e| e.into_inner());
                let mut out = types::shared();
                for t in catalog.types() {
                    if !out.iter().any(|d| &d.name == t) {
                        out.push(kitchen_contract::TypeDescription {
                            name: t.clone(),
                            summary: format!("{}'s type", self.app),
                            formats: vec![],
                            axes: vec![],
                        });
                    }
                }
                Ok(Answer::Types { types: out })
            }
            Request::Ops { filter } => Ok(Answer::Ops { ops: self.ops(&filter) }),
            Request::PipelineCheck { pipeline } => {
                let catalog = self.catalog.read().unwrap_or_else(|e| e.into_inner());
                Ok(match pipeline.check(&catalog) {
                    Ok(plan) => Answer::Checked { order: plan.order, margin: plan.margin, problems: vec![] },
                    Err(problems) => Answer::Checked {
                        order: vec![],
                        margin: kitchen_contract::Margin::NONE,
                        problems: problems.iter().map(|p| p.to_string()).collect(),
                    },
                })
            }
            Request::Run { target, fillings, options } => {
                if fillings.is_empty() {
                    return Err(RuntimeError::Invalid("a run needs at least one filling of its sources".into()));
                }
                let mut started = Vec::new();
                for filling in fillings {
                    started.push(self.start(caller, target.clone(), filling, options.clone())?);
                }
                let batch = if started.len() == 1 { started[0].clone() } else { format!("batch-{}", started[0]) };
                Ok(Answer::Started { batch, runs: started })
            }
            Request::RunWatch { run } => Ok(Answer::Run { state: self.run_state(&run)? }),
            Request::RunCancel { run } => {
                let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
                let e = runs.get(&run).ok_or_else(|| RuntimeError::NotFound(format!("no run {run} in progress")))?;
                e.cancel.cancel();
                Ok(Answer::Done)
            }
            Request::Results { filter } => Ok(Answer::Results { results: self.results(&filter)? }),
            Request::ResultRead { id } => {
                let path = self.store.locate(&id).map_err(|e| RuntimeError::NotFound(e.to_string()))?;
                if path.is_dir() {
                    return Err(RuntimeError::Invalid(format!(
                        "{} is a folder: read its arrays by range (result.array, result.range)",
                        id.short()
                    )));
                }
                Ok(Answer::Bytes { bytes: std::fs::read(&path).map_err(|e| RuntimeError::Io(e.to_string()))? })
            }
            Request::ResultArray { id, array } => {
                let info = kitchen_store::array_info(&self.folder_of(&id)?, &array)
                    .map_err(|e| RuntimeError::Invalid(e.to_string()))?;
                Ok(Answer::Array { dtype: info.dtype, shape: info.shape, chunks: info.chunks })
            }
            Request::ResultRange { id, array, start, size, compression } => {
                check_compression(&compression)?;
                let (dtype, data) =
                    kitchen_store::read_region(&self.folder_of(&id)?, &array, &start, &size, MAX_REGION_BYTES)
                        .map_err(|e| RuntimeError::Invalid(e.to_string()))?;
                Ok(Answer::Region { dtype, start, size, data, compression })
            }
            Request::ResultExport { id, path } => {
                // A relative path is inside the runtime's folder (a page's, a server's)
                let path = if path.is_relative() {
                    let path = inside(&self.folder, &path)?;
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir)
                            .map_err(|e| RuntimeError::Io(format!("{}: {e}", dir.display())))?;
                    }
                    path
                } else {
                    path
                };
                self.store.export(&id, &path).map_err(io)?;
                Ok(Answer::Done)
            }
            Request::Lineage { id } => Ok(Answer::Lineage { runs: self.store.lineage(&id).map_err(io)? }),
            Request::Sources => Ok(Answer::Sources { sources: self.runner.sources(&self.folder)? }),
            Request::SourceDescribe { path } => {
                let path = inside(&self.folder, Path::new(&path))?;
                Ok(Answer::Described { description: self.runner.describe(&path)? })
            }
            Request::SourceRange { path, array, start, size, compression } => {
                check_compression(&compression)?;
                if start.len() != size.len() {
                    return Err(RuntimeError::Invalid("a region's start and size have one value per dimension".into()));
                }
                let elements: u64 = size.iter().product();
                if elements.saturating_mul(8) > MAX_REGION_BYTES as u64 {
                    return Err(RuntimeError::Invalid(format!("a region of {elements} elements: ask for tiles")));
                }
                let path = inside(&self.folder, Path::new(&path))?;
                let (dtype, data) = self.runner.source_range(&path, &array, &start, &size)?;
                Ok(Answer::Region { dtype, start, size, data, compression })
            }
            Request::Preview { target, filling, start, size, options } => {
                let mut inputs = BTreeMap::new();
                for (name, s) in filling {
                    let p = match s {
                        Source::Result { id } => {
                            self.store.locate(&id).map_err(|e| RuntimeError::NotFound(e.to_string()))?
                        }
                        Source::Path { path, .. } => inside(&self.folder, &path)?,
                    };
                    inputs.insert(name, p);
                }
                let outputs = self.runner.preview_cancellable(&target, &inputs, &start, &size, &options, cancel)?;
                Ok(Answer::Previewed { outputs })
            }
            Request::AppCall { method, body } if self.runner.starts_run(&method) => {
                let run = self.start_app(caller, reach, &method, body)?;
                Ok(Answer::AppAnswer { body: serde_json::json!({ "run": run }) })
            }
            Request::AppCall { method, body } => {
                Ok(Answer::AppAnswer { body: self.runner.app_call_by(caller, reach, &self.folder, &method, body)? })
            }
            Request::TableOpen { path, steps } => {
                let path = self.runner.table_path(&self.folder, &path)?;
                Ok(Answer::Table { info: self.runner.table_open(&self.folder, &path, steps)? })
            }
            Request::TableRange { table, columns, start, len, view, compression } => {
                let (total, ipc) = self.runner.table_range(&table, &columns, start, len, &view)?;
                Ok(Answer::Rows { rows: crate::TableRows { start, total, ipc, compression } })
            }
            Request::TableClose { table } => self.runner.table_close(&table).map(|_| Answer::Done),
            Request::Methods => Ok(Answer::Methods { methods: self.runner.methods(), kinds: self.documents.kinds() }),
            Request::DocOpen { kind, path } => self.open_doc_at(caller, &kind, &path),
            Request::Docs => Ok(Answer::Docs { docs: self.documents.docs(reach) }),
            Request::DocGet { doc } => Ok(Answer::Doc { state: self.documents.get(&doc)? }),
            Request::DocApply { doc, edits, if_revision } => {
                let (info, made) = self.documents.apply_by(caller, reach, &doc, edits, if_revision)?;
                Ok(Answer::Applied { info, made })
            }
            Request::DocUndo { doc, redo } => Ok(Answer::Doc { state: self.documents.undo(caller, &doc, redo)? }),
            Request::DocSave { doc } => Ok(Answer::Doc { state: self.documents.save(caller, &doc)? }),
            Request::DocDiscard { doc } => Ok(Answer::Doc { state: self.documents.discard(caller, &doc)? }),
            Request::DocClose { doc } => self.documents.close(caller, &doc).map(|_| Answer::Done),
            Request::Subscribe { .. } => Err(RuntimeError::Unsupported(
                "a subscription is answered more than once: Runtime::subscribe, not call".into(),
            )),
            Request::SourceView { view } => self.view(view, cancel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_path_stays_inside_the_folder() {
        let dir = std::env::temp_dir().join(format!("kitchen-inside-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("slides")).unwrap();
        let dir = dir.canonicalize().unwrap();
        assert_eq!(inside(&dir, Path::new("slides/a.zarr")).unwrap(), dir.join("slides/a.zarr"));
        assert_eq!(inside(&dir, &dir.join("slides")).unwrap(), dir.join("slides"));
        for bad in ["../etc/passwd", "slides/../../x", "/etc/passwd"] {
            assert!(matches!(inside(&dir, Path::new(bad)), Err(RuntimeError::Forbidden(_))), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", dir.join("out")).unwrap();
            assert!(inside(&dir, Path::new("out/passwd")).is_err(), "a link leading out is refused");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
