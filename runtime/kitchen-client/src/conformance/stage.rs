//! What the rules are tried on: a runtime over a folder of its own, a small app (its [`Runner`]),
//! and one kind of document, a list of texts kept as the lines of a file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kitchen_contract::{Catalog, Format, OpSpec, ParamValue, PortSpec, Type};
use serde_json::{Value, json};

use super::{Reached, Way};
use crate::{
    AppRun, Caller, Cancel, DocInfo, DocKind, DocState, Document, Documents, Event, Events, Job, Kind, Local, Made,
    Method, Overview, OverviewState, PreviewOutput, Produced, Reach, Reply, Runner, RuntimeError, SourceEntry,
    SourceView, TableInfo, Target, TellOverview, Viewed, ViewedBlock, Watched,
};

/// How long a rule waits for what must happen.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// A runtime of its own for one rule, and the ways to reach it.
pub struct Desk {
    pub reached: Reached,
    /// The runtime itself, as its own process has it.
    pub local: Arc<Local>,
    pub app: Arc<App>,
    pub folder: PathBuf,
}

impl Desk {
    pub fn new(way: &Way) -> Self {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let name = format!("kitchen-conformance-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        std::fs::write(folder.join("fruit.list"), "apple\npear\n").unwrap();
        std::fs::write(folder.join("note.raw"), "a note").unwrap();
        let mut catalog = Catalog::new([Type::new("note")]);
        let copy = OpSpec::new("conform:copy", "Copy");
        let copy = copy.input(PortSpec::new("note", "note")).output(PortSpec::new("copy", "note"));
        catalog.add(copy).unwrap();
        catalog.add(OpSpec::new("conform:wait", "Wait").output(PortSpec::new("copy", "note"))).unwrap();
        let app = Arc::new(App::default());
        app.documents.add(Arc::new(Lists));
        let local = Local::new("conform", catalog, &folder, app.clone(), 2).unwrap();
        let local = local.with_documents(app.documents.clone());
        let local = Arc::new(local);
        Self { reached: way(local.clone()), local, app, folder }
    }

    /// The list `fruit.list` (apple, pear), opened by Ana.
    pub fn fruit(&self) -> DocState {
        self.reached.ana.open_doc(&ana(), "list", "fruit.list").unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub fn ana() -> Caller {
    Caller::new("ana", "app")
}

pub fn ben() -> Caller {
    Caller::new("ben", "agent")
}

pub fn cyd() -> Caller {
    Caller::new("cyd", "page")
}

pub fn add(text: &str) -> Value {
    json!({ "add": text })
}

pub fn remove(id: u64) -> Value {
    json!({ "remove": id })
}

/// A list's texts, in order.
pub fn texts(state: &DocState) -> Vec<String> {
    let items = state.body["items"].as_array().cloned().unwrap_or_default();
    items.iter().map(|i| i["text"].as_str().unwrap_or_default().to_string()).collect()
}

pub fn watch_docs(docs: &[&DocInfo]) -> Watched {
    Watched { docs: docs.iter().map(|d| d.doc.clone()).collect(), ..Default::default() }
}

pub fn next(events: &Events) -> Event {
    events.recv_timeout(PATIENCE).expect("an event")
}

/// Waits until `there` is so.
pub fn until(what: &str, there: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !there() {
        assert!(Instant::now() < end, "{what}: never");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Rows as a view shows them: sample `i` of row `r` is `1000 r + i`.
fn shown(rows: &[u32], start: u64, end: u64, width: u32) -> ViewedBlock {
    let sample = |row: u32, i: u64| (u64::from(row) * 1000 + i) as f32;
    let (samples, width, count) = (end - start, u64::from(width), rows.len() as u64);
    if samples <= 2 * width {
        let values = rows.iter().flat_map(|&r| (start..end).map(move |i| sample(r, i))).collect();
        return ViewedBlock { reduced: false, complete: true, shape: vec![count, samples], values };
    }
    let column = |c: u64| start + c * samples / width;
    let mut values = Vec::new();
    for &row in rows {
        for c in 0..width {
            values.extend([sample(row, column(c)), sample(row, column(c + 1) - 1)]);
        }
    }
    ViewedBlock { reduced: true, complete: true, shape: vec![count, width, 2], values }
}

/// An overview of 100 samples with `parts` of its four parts built.
pub fn overview_after(parts: u64) -> OverviewState {
    OverviewState { done: 25 * parts, total: 100, built: (0..4).map(|part| part < parts).collect() }
}

/// The app: its calls do the least that can be told from the answer.
#[derive(Default)]
pub struct App {
    /// The runtime's, held here too.
    documents: Arc<Documents>,
    /// Lets `conform:wait` end.
    pub go: AtomicBool,
    /// Slow views begun, and those that were stopped.
    pub viewing: AtomicUsize,
    pub stopped: AtomicUsize,
    /// Calls of `poke`.
    pub poked: AtomicUsize,
    /// Who watches the overview, and the parts each was told of.
    pub overviews: Mutex<Vec<(u64, TellOverview)>>,
}

fn failed(e: std::io::Error) -> RuntimeError {
    RuntimeError::Io(e.to_string())
}

impl Runner for App {
    fn run(&self, job: &Job, cancel: &Cancel, progress: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String> {
        let text = match job.inputs.get("note") {
            Some(path) => std::fs::read(path).map_err(|e| e.to_string())?,
            None => {
                progress(1, 2);
                while !self.go.load(Ordering::Relaxed) {
                    if cancel.is_cancelled() {
                        return Err("stopped".into());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                b"waited".to_vec()
            }
        };
        let path = job.out_dir.join("copy.raw");
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        progress(2, 2);
        let format = Format::parse("raw")?;
        Ok(vec![Produced { name: "copy".into(), path, ty: Type::new("note"), format }])
    }

    fn sources(&self, folder: &Path) -> Result<Vec<SourceEntry>, RuntimeError> {
        let there = folder.join("note.raw").exists();
        let format = Format::parse("raw").map_err(RuntimeError::Invalid)?;
        Ok(there.then(|| SourceEntry { path: "note.raw".into(), ty: Type::new("note"), format }).into_iter().collect())
    }

    fn describe(&self, path: &Path) -> Result<Value, RuntimeError> {
        Ok(json!({ "bytes": std::fs::metadata(path).map_err(failed)?.len() }))
    }

    fn source_range(
        &self,
        path: &Path,
        _: &str,
        start: &[u64],
        size: &[u64],
    ) -> Result<(String, Vec<u8>), RuntimeError> {
        let bytes = std::fs::read(path).map_err(failed)?;
        let (from, to) = (start[0] as usize, (start[0] + size[0]) as usize);
        let part = bytes.get(from..to).ok_or_else(|| RuntimeError::Invalid("past the end".into()))?;
        Ok(("u8".into(), part.to_vec()))
    }

    fn preview(
        &self,
        _: &Target,
        _: &BTreeMap<String, PathBuf>,
        _: &[u64],
        size: &[u64],
        _: &BTreeMap<String, Value>,
    ) -> Result<Vec<PreviewOutput>, RuntimeError> {
        let data = vec![7; size.iter().product::<u64>() as usize];
        let (ty, dtype) = (Type::new("note"), "u8".to_string());
        Ok(vec![PreviewOutput { name: "copy".into(), ty, dtype, shape: size.to_vec(), data }])
    }

    fn views(&self) -> bool {
        true
    }

    /// Sample `i` of row `r` is `1000 r + i`. `slow.raw` never ends unless it is stopped.
    fn source_view(&self, path: &Path, view: &SourceView, cancel: &Cancel) -> Result<Viewed, RuntimeError> {
        if path.ends_with("slow.raw") {
            self.viewing.fetch_add(1, Ordering::SeqCst);
            let end = Instant::now() + 2 * PATIENCE;
            while !cancel.is_cancelled() {
                if Instant::now() > end {
                    return Err(RuntimeError::Io("nobody stopped the view".into()));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            self.stopped.fetch_add(1, Ordering::SeqCst);
            return Err(RuntimeError::Io("stopped".into()));
        }
        let first = shown(&view.rows, view.start, view.end, view.width);
        let blocks = view.blocks.iter().map(|b| shown(&b.rows, b.start, b.end, b.width)).collect();
        let ViewedBlock { reduced, complete, shape, values } = first;
        Ok(Viewed { reduced, complete, shape, values, blocks })
    }

    /// Built in four parts, one at each call of `poke` and the first two at once.
    fn watch_overview(&self, path: &Path, _: &Overview, tell: TellOverview) -> Result<(), RuntimeError> {
        if !path.ends_with("note.raw") {
            return Err(RuntimeError::NotFound(format!("no overview of {}", path.display())));
        }
        if tell(overview_after(2)) {
            self.overviews.lock().unwrap().push((2, tell));
        }
        Ok(())
    }

    fn methods(&self) -> Vec<Method> {
        let any = json!({});
        let method = |name: &str, summary: &str, changes: bool| Method {
            name: name.into(),
            summary: summary.into(),
            changes,
            starts_run: name == "linger",
            takes: any.clone(),
            gives: any.clone(),
        };
        vec![
            method("echo", "Gives back what it was given", false),
            method("poke", "Counts", true),
            method("linger", "Takes long: counts to a number, or waits until it is stopped", true),
        ]
    }

    fn table_open(&self, _: &Path, path: &Path, _: Value) -> Result<TableInfo, RuntimeError> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(TableInfo { id: "t1".into(), name, rows: 3, ..Default::default() })
    }

    fn table_range(
        &self,
        table: &str,
        _: &[String],
        start: u64,
        len: u64,
        _: &Value,
    ) -> Result<(u64, Vec<u8>), RuntimeError> {
        if table != "t1" {
            return Err(RuntimeError::NotFound(format!("no open table {table}")));
        }
        Ok((3, (start..start + len).map(|i| i as u8).collect()))
    }

    /// `where`: the document whose id it is given.
    fn app_call_by(
        &self,
        caller: &Caller,
        reach: Reach,
        folder: &Path,
        method: &str,
        body: Value,
    ) -> Result<Value, RuntimeError> {
        if method != "where" {
            return self.app_call(folder, method, body);
        }
        let id = body.as_str().unwrap_or_default();
        self.documents.check(id, reach)?;
        let (path, info) = (self.documents.path(id)?, self.documents.info(id)?);
        let client = reach == Reach::Clients;
        Ok(json!({
            "path": path.to_string_lossy(), "revision": info.revision, "client": client, "by": caller.by,
        }))
    }

    /// `linger`: a number to count to, nothing to wait, `"trip"` to panic; other bodies are refused.
    fn app_start(&self, _: &Caller, _: Reach, _: &Path, method: &str, body: Value) -> Result<AppRun, RuntimeError> {
        let to = match &body {
            Value::Null => None,
            Value::String(trip) if trip == "trip" => return Ok(AppRun::new(|_, _| panic!("tripped"))),
            body => Some(body.as_u64().ok_or_else(|| RuntimeError::Invalid(format!("{method}: {body}")))? as usize),
        };
        Ok(AppRun::new(move |cancel, progress| {
            let Some(to) = to else {
                progress(1, 2);
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                return Err("stopped".into());
            };
            (1..=to).for_each(|n| progress(n, to));
            Ok(Made::nothing().with("counted", to))
        })
        .with("to", ParamValue::Integer(to.unwrap_or_default() as i64)))
    }

    /// `echo`, `poke`, and `whisper`, which `methods` does not tell of.
    fn app_call(&self, _: &Path, method: &str, body: Value) -> Result<Value, RuntimeError> {
        match method {
            "echo" | "whisper" => Ok(body),
            "poke" => {
                self.overviews.lock().unwrap().retain_mut(|(parts, tell)| {
                    *parts += 1;
                    tell(overview_after(*parts)) && *parts < 4
                });
                Ok(json!(self.poked.fetch_add(1, Ordering::SeqCst) + 1))
            }
            other => Err(RuntimeError::Unsupported(format!("no call {other}"))),
        }
    }
}

/// Lists of texts. An edit is `{"add": text}`, which makes the new item's number, or
/// `{"remove": number}`.
struct Lists;

impl Kind for Lists {
    fn describe(&self) -> DocKind {
        DocKind {
            kind: "list".into(),
            summary: "A list of texts, a line each".into(),
            edit: json!({
                "type": "object",
                "properties": { "add": { "type": "string" }, "remove": { "type": "integer" } },
            }),
            body: json!({
                "type": "object",
                "properties": { "items": { "type": "array" }, "log": { "type": "array" } },
            }),
        }
    }

    fn open(&self, path: &Path) -> Reply<Box<dyn Document>> {
        let read =
            std::fs::read_to_string(path).map_err(|e| RuntimeError::NotFound(format!("{}: {e}", path.display())))?;
        let items: Vec<(u64, String)> = read.lines().map(String::from).zip(1..).map(|(t, i)| (i, t)).collect();
        let made = items.len() as u64;
        let now = State { items, log: Vec::new() };
        Ok(Box::new(List { path: path.into(), read, made, now, done: Vec::new(), undone: Vec::new() }))
    }
}

#[derive(Clone)]
struct State {
    items: Vec<(u64, String)>,
    /// Who made each edit, and when.
    log: Vec<Arc<(Caller, u64)>>,
}

impl State {
    fn text(&self) -> String {
        self.items.iter().map(|(_, text)| format!("{text}\n")).collect()
    }
}

struct List {
    path: PathBuf,
    /// The file as it was read or written last.
    read: String,
    /// The last number given to an item: never given again.
    made: u64,
    now: State,
    done: Vec<State>,
    undone: Vec<State>,
}

impl Document for List {
    fn body(&self) -> Reply<Value> {
        let items: Vec<Value> = self.now.items.iter().map(|(id, text)| json!({ "id": id, "text": text })).collect();
        let made = |(by, at): &(Caller, u64)| json!({ "by": by.by, "via": by.via, "at": at });
        let log: Vec<Value> = self.now.log.iter().map(|m| made(m)).collect();
        Ok(json!({ "items": items, "log": log }))
    }

    fn apply(&mut self, caller: &Caller, edits: &[Value]) -> Reply<Vec<Value>> {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let (mut next, mut last, mut made) = (self.now.clone(), self.made, Vec::new());
        for edit in edits {
            if let Some(text) = edit["add"].as_str() {
                last += 1;
                next.items.push((last, text.into()));
                made.push(json!(last));
            } else if let Some(id) = edit["remove"].as_u64() {
                let place = next.items.iter().position(|(i, _)| *i == id);
                next.items.remove(place.ok_or_else(|| RuntimeError::Invalid(format!("no item {id} now")))?);
                made.push(Value::Null);
            } else {
                return Err(RuntimeError::Invalid(format!("not an edit: {edit}")));
            }
            next.log.push(Arc::new((caller.clone(), at)));
        }
        self.done.push(std::mem::replace(&mut self.now, next));
        self.undone.clear();
        self.made = last;
        Ok(made)
    }

    fn undo(&mut self) -> bool {
        let Some(before) = self.done.pop() else { return false };
        self.undone.push(std::mem::replace(&mut self.now, before));
        true
    }

    fn redo(&mut self) -> bool {
        let Some(after) = self.undone.pop() else { return false };
        self.done.push(std::mem::replace(&mut self.now, after));
        true
    }

    fn history(&self) -> (bool, bool) {
        (!self.done.is_empty(), !self.undone.is_empty())
    }

    fn unsaved(&self) -> bool {
        self.now.text() != self.read
    }

    fn save(&mut self) -> Reply<()> {
        if std::fs::read_to_string(&self.path).map_err(failed)? != self.read {
            return Err(RuntimeError::Conflict(format!("{} was changed by something else", self.path.display())));
        }
        let text = self.now.text();
        std::fs::write(&self.path, &text).map_err(failed)?;
        self.read = text;
        Ok(())
    }

    fn discard(&mut self) -> Reply<()> {
        self.read = std::fs::read_to_string(&self.path).map_err(failed)?;
        let numbers = self.made + 1..;
        self.now.items = numbers.zip(self.read.lines().map(String::from)).collect();
        self.made += self.now.items.len() as u64;
        self.now.log.clear();
        self.done.clear();
        self.undone.clear();
        Ok(())
    }
}
