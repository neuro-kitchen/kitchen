//! A runtime's tools ([`RuntimeTools`]): the documents, the sources, the runs and the app's own
//! calls, as the runtime describes them.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use kitchen_client::{Answer, Caller, Cancel, DocKind, Method, OpsFilter, Reply, Request, Runtime, RuntimeError};
use serde_json::{Value, json};

use crate::schema::{Body, arguments, define, object, placed};
use crate::server::{Answering, Failed, McpServer, ToolInfo, Tools, tool_name};

/// What a tool does.
#[derive(Clone, Debug, PartialEq)]
enum Does {
    Docs,
    Open,
    Get,
    /// Applies edits (of the kind the tool is named for).
    Edit,
    Undo,
    Redo,
    Save,
    Discard,
    Close,
    Methods,
    Sources,
    Describe,
    Ops,
    Run,
    Watch,
    Cancel,
    /// Makes the app's own call.
    App {
        method: String,
        body: Body,
    },
}

/// The tools of a runtime, for one agent. Every call is made as a client's: nothing outside the
/// runtime's folder is named. The documents opened through them are closed when this is dropped.
pub struct RuntimeTools(Arc<Shared>);

struct Shared {
    runtime: Arc<dyn Runtime>,
    caller: Caller,
    kinds: Vec<String>,
    tools: Vec<(ToolInfo, Does)>,
    /// The documents opened here and not closed.
    opened: Mutex<BTreeSet<String>>,
}

impl RuntimeTools {
    /// The tools of `runtime`, whose calls are `by`'s through `mcp`. What the runtime has is asked
    /// once, here.
    pub fn new(runtime: Arc<dyn Runtime>, by: impl Into<String>) -> Reply<Self> {
        let caller = Caller::new(by, "mcp");
        let (methods, kinds) = runtime.methods(&caller)?;
        let ops = runtime.ops(&caller, OpsFilter::default()).is_ok_and(|ops| !ops.is_empty());
        let tools = tools_of(&kinds, &methods, ops);
        let kinds = kinds.into_iter().map(|k| k.kind).collect();
        Ok(Self(Arc::new(Shared { runtime, caller, kinds, tools, opened: Mutex::default() })))
    }

    /// These tools as a server named `name`; `about`: what the app is, told to the agent before how
    /// the tools go together.
    pub fn server(self, name: &str, version: &str, about: &str) -> McpServer {
        let mut told = format!("{about}\n\nPaths are relative to the folder served; nothing outside it can be named.");
        if let Some(kind) = self.0.kinds.first() {
            told += &format!(
                " Work on a document: `doc_open` it, read it with the tools that take its id (`doc`), change it \
                 with its kind's edit tool (`{}`), take a change back with `doc_undo`. Nothing is written until \
                 `doc_save`. Others may edit the same document: what they did is in it when it is read again.",
                edit_tool(kind)
            );
        }
        McpServer::new(name, version, told.trim_start(), Arc::new(self))
    }
}

impl Tools for RuntimeTools {
    fn tools(&self) -> Vec<ToolInfo> {
        self.0.tools.iter().map(|(tool, _)| tool.clone()).collect()
    }

    fn call(&self, name: String, arguments: Value, cancel: Cancel) -> Answering {
        let shared = self.0.clone();
        Box::pin(async move {
            // The runtime answers on the thread that asks, and may take long
            tokio::task::spawn_blocking(move || shared.call(&name, arguments, &cancel))
                .await
                .unwrap_or_else(|e| Err(RuntimeError::Io(format!("the call failed inside the app: {e}"))))
                .map_err(|e| Failed::Refused(e.to_string()))
        })
    }
}

impl Shared {
    fn opened(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.opened.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn call(&self, name: &str, arguments: Value, cancel: &Cancel) -> Reply<Value> {
        let (tool, does) = self
            .tools
            .iter()
            .find(|(tool, _)| tool.name == name)
            .ok_or_else(|| RuntimeError::NotFound(format!("no tool {name:?} (tools/list names them)")))?;
        let arguments = if arguments.is_null() { json!({}) } else { arguments };
        if !matches!(does, Does::App { .. }) {
            known(&tool.schema, &arguments)?;
        }
        let request = request(does, arguments)?;
        let closing = if let Request::DocClose { doc } = &request { Some(doc.clone()) } else { None };
        let answer = self.runtime.call_from_client_cancellable(&self.caller, request, cancel)?;
        if let Some(doc) = closing {
            self.opened().remove(&doc);
        }
        if let (Does::Open, Answer::Doc { state }) = (does, &answer) {
            self.opened().insert(state.info.doc.clone());
        }
        told(answer)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let opened = std::mem::take(&mut *self.opened());
        for doc in opened {
            // Closed already, when its app let it go
            let _ = self.runtime.call_from_client(&self.caller, Request::DocClose { doc });
        }
    }
}

/// The name of `kind`'s edit tool.
fn edit_tool(kind: &str) -> String {
    tool_name(&format!("{kind}_edit"))
}

/// Refuses an argument the tool does not have: a misspelt one would be left out in silence.
fn known(schema: &Value, arguments: &Value) -> Reply<()> {
    let Some(taken) = schema["properties"].as_object() else { return Ok(()) };
    let given = arguments.as_object().into_iter().flatten();
    for (name, _) in given {
        if !taken.contains_key(name) {
            let names: Vec<&str> = taken.keys().map(String::as_str).collect();
            let names = if names.is_empty() { "nothing".to_string() } else { names.join(", ") };
            return Err(RuntimeError::Invalid(format!("no argument {name:?}: this tool takes {names}")));
        }
    }
    Ok(())
}

fn text(arguments: &Value, name: &str) -> Reply<String> {
    match arguments.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(RuntimeError::Invalid(format!("`{name}` is missing, or is not text"))),
    }
}

/// The call that `does` makes with `arguments`.
fn request(does: &Does, mut arguments: Value) -> Reply<Request> {
    let doc = || text(&arguments, "doc");
    Ok(match does {
        Does::Docs => Request::Docs,
        Does::Open => Request::DocOpen { kind: text(&arguments, "kind")?, path: text(&arguments, "path")? },
        Does::Get => Request::DocGet { doc: doc()? },
        Does::Edit => {
            let doc = doc()?;
            let if_revision = match arguments.get("if_revision") {
                None | Some(Value::Null) => None,
                Some(revision) => Some(revision.as_u64().ok_or_else(|| {
                    RuntimeError::Invalid("`if_revision` is the `revision` of an answer, a whole number".into())
                })?),
            };
            let Some(Value::Array(edits)) = arguments.get_mut("edits").map(Value::take) else {
                return Err(RuntimeError::Invalid("`edits` is a list of edits, also for one".into()));
            };
            Request::DocApply { doc, edits, if_revision }
        }
        Does::Undo => Request::DocUndo { doc: doc()?, redo: false },
        Does::Redo => Request::DocUndo { doc: doc()?, redo: true },
        Does::Save => Request::DocSave { doc: doc()? },
        Does::Discard => Request::DocDiscard { doc: doc()? },
        Does::Close => Request::DocClose { doc: doc()? },
        Does::Methods => Request::Methods,
        Does::Sources => Request::Sources,
        Does::Describe => Request::SourceDescribe { path: text(&arguments, "path")? },
        Does::Ops => Request::Ops { filter: read("ops", arguments)? },
        Does::Run => {
            let op = text(&arguments, "op")?;
            let mut given = |name: &str| arguments.get_mut(name).map_or(json!({}), Value::take);
            let (params, filling) = (given("params"), given("inputs"));
            read(
                "run",
                json!({
                    "call": "run",
                    "target": { "kind": "op", "op": op, "params": params },
                    "fillings": [filling],
                }),
            )?
        }
        Does::Watch => Request::RunWatch { run: text(&arguments, "run")? },
        Does::Cancel => Request::RunCancel { run: text(&arguments, "run")? },
        Does::App { method, body } => {
            Request::AppCall { method: method.clone(), body: body.of(arguments).map_err(RuntimeError::Invalid)? }
        }
    })
}

fn read<T: serde::de::DeserializeOwned>(tool: &str, arguments: Value) -> Reply<T> {
    serde_json::from_value(arguments).map_err(|e| RuntimeError::Invalid(format!("{tool}: {e}")))
}

/// An answer as the object an agent reads.
fn told(answer: Answer) -> Reply<Value> {
    let value = match answer {
        Answer::AppAnswer { body } => body,
        Answer::Described { description } => description,
        Answer::Done => json!({ "done": true }),
        other => {
            let mut fields =
                serde_json::to_value(other).map_err(|e| RuntimeError::Io(format!("the answer as JSON: {e}")))?;
            if let Some(fields) = fields.as_object_mut() {
                fields.remove("answer");
            }
            // A document's `info` and `body`, a run's state: not one level down
            match fields.get_mut("state").map(Value::take) {
                Some(state) => state,
                None => fields,
            }
        }
    };
    Ok(if value.is_object() { value } else { json!({ "answer": value }) })
}

/// The tools of an app with `kinds` of document and `methods`, and whether it has `ops`. Each name
/// once.
fn tools_of(kinds: &[DocKind], methods: &[Method], ops: bool) -> Vec<(ToolInfo, Does)> {
    let mut tools = Vec::new();
    if !kinds.is_empty() {
        tools.extend(document_tools(kinds));
    }
    tools.push((
        reads("sources", "List the sources", "What the folder holds that this app reads.", object(json!({}), &[])),
        Does::Sources,
    ));
    tools.push((
        reads(
            "source_describe",
            "Describe a source",
            "What a source holds (its signals, sizes, rates), as the app describes it.",
            object(json!({ "path": string("The source, as `sources` names it.") }), &["path"]),
        ),
        Does::Describe,
    ));
    // A run is watched and stopped also when only the app's own calls start one
    if ops || methods.iter().any(|m| m.starts_run) {
        tools.extend(run_tools().into_iter().filter(|(_, does)| ops || matches!(does, Does::Watch | Does::Cancel)));
    }
    tools.push((
        reads(
            "methods",
            "Describe every call",
            "The app's own calls and kinds of document with their whole JSON Schemas, those of the answers and of \
             a document's body too. The tools' own schemas are enough to call them.",
            object(json!({}), &[]),
        ),
        Does::Methods,
    ));
    for m in methods {
        let (schema, body) = arguments(&m.takes);
        let tool = ToolInfo {
            name: tool_name(&m.name),
            title: m.name.clone(),
            description: match m.starts_run {
                true => format!("{} Runs in the background: `run` in the answer is the id to watch.", m.summary),
                false => m.summary.clone(),
            },
            schema,
            read_only: !m.changes,
            destructive: None,
        };
        tools.push((tool, Does::App { method: m.name.clone(), body }));
    }
    let mut taken = BTreeSet::new();
    for (tool, _) in &mut tools {
        let name = tool.name.clone();
        let mut again = 2;
        while !taken.insert(tool.name.clone()) {
            tool.name = format!("{name}_{again}");
            again += 1;
        }
    }
    tools
}

fn string(what: &str) -> Value {
    json!({ "type": "string", "description": what })
}

fn reads(name: &str, title: &str, description: &str, schema: Value) -> ToolInfo {
    ToolInfo {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        schema,
        read_only: true,
        destructive: None,
    }
}

fn changes(tool: ToolInfo, destructive: Option<bool>) -> ToolInfo {
    ToolInfo { read_only: false, destructive, ..tool }
}

fn document_tools(kinds: &[DocKind]) -> Vec<(ToolInfo, Does)> {
    let of_doc = || object(json!({ "doc": string("The document's id, as `doc_open` answered it.") }), &["doc"]);
    let named: Vec<&str> = kinds.iter().map(|k| k.kind.as_str()).collect();
    let about: Vec<String> = kinds.iter().map(|k| format!("{}: {}", k.kind, k.summary)).collect();
    let open = object(
        json!({
            "kind": { "type": "string", "enum": named, "description": about.join("; ") },
            "path": string("Its file or folder, relative to the folder served."),
        }),
        &["kind", "path"],
    );
    let mut tools = vec![
        (
            reads("docs", "List open documents", "The documents open now, with their ids.", object(json!({}), &[])),
            Does::Docs,
        ),
        (
            reads(
                "doc_open",
                "Open a document",
                "Opens a document: `info.doc` is its id, which the other tools take; `body` is what it holds. One \
                 that is open already is given as it is, with everybody's edits.",
                open,
            ),
            Does::Open,
        ),
        (reads("doc_get", "Read a document", "Where a document is now, and what it holds.", of_doc()), Does::Get),
    ];
    for kind in kinds {
        let (edit, definitions) = placed(&kind.edit, "#/properties/edits/items");
        let mut schema = object(
            json!({
                "doc": string("The document's id, as `doc_open` answered it."),
                "edits": { "type": "array", "items": edit, "minItems": 1, "description": "The edits, in order." },
                "if_revision": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Refuse the edits unless the document is still at this `revision` (nobody \
                                    changed it since it was read).",
                },
            }),
            &["doc", "edits"],
        );
        define(&mut schema, definitions);
        let tool = reads(
            &edit_tool(&kind.kind),
            &format!("Edit a document: {}", kind.kind),
            &format!(
                "Edits an open {} ({}). The edits of one call are applied together, or none of them, and undone \
                 together. `made` in the answer says what each made, such as a new id. Not written until `doc_save`.",
                kind.kind, kind.summary
            ),
            schema,
        );
        tools.push((changes(tool, Some(false)), Does::Edit));
    }
    let undo = reads(
        "doc_undo",
        "Undo",
        "Takes the last edit call on a document back, whoever made it; what it holds then.",
        of_doc(),
    );
    let redo = reads("doc_redo", "Redo", "Puts back what was undone last; what the document holds then.", of_doc());
    let save = reads(
        "doc_save",
        "Save a document",
        "Writes a document's edits to its file or folder. Refused when something else changed the file meanwhile.",
        of_doc(),
    );
    let discard = reads(
        "doc_discard",
        "Discard unsaved edits",
        "Throws every unsaved edit of a document away, everybody's: it is what its file holds. Nothing takes it \
         back; `doc_undo` takes back one edit.",
        of_doc(),
    );
    let close = reads(
        "doc_close",
        "Close a document",
        "Says you are done with a document. Unsaved edits are not written, and keep it open.",
        of_doc(),
    );
    tools.extend([
        (changes(undo, Some(false)), Does::Undo),
        (changes(redo, Some(false)), Does::Redo),
        (changes(save, None), Does::Save),
        (changes(discard, Some(true)), Does::Discard),
        (close, Does::Close),
    ]);
    tools
}

fn run_tools() -> Vec<(ToolInfo, Does)> {
    let ops = object(
        json!({
            "search": string("Only ops whose title, id, family or summary hold every word."),
            "family": string("Only this family."),
        }),
        &[],
    );
    let filled = json!({
        "type": "object",
        "description": "What fills each of the op's inputs, by its name.",
        "additionalProperties": {
            "type": "object",
            "properties": {
                "by": { "type": "string", "enum": ["path", "result"] },
                "path": string("By path: a source, as `sources` names it."),
                "type": string("By path: its type, as `sources` says."),
                "format": string("By path: its format, as `sources` says."),
                "id": string("By result: the id of an earlier run's output."),
            },
            "required": ["by"],
        },
    });
    let run = object(
        json!({
            "op": string("The op's id, as `ops` names it."),
            "params": { "type": "object", "description": "Its parameters; what is left out takes its default." },
            "inputs": filled,
        }),
        &["op"],
    );
    let of_run = || object(json!({ "run": string("The run's id, as `run` answered it.") }), &["run"]);
    let start = reads("run", "Run an op", "Starts an op in the background: `runs` has the run's id to watch.", run);
    let cancel = reads("run_cancel", "Stop a run", "Stops a run between its pieces.", of_run());
    vec![
        (
            reads("ops", "List the ops", "The operations that can run, with their inputs and parameters.", ops),
            Does::Ops,
        ),
        (changes(start, Some(false)), Does::Run),
        (
            reads("run_watch", "Watch a run", "Where a run is: queued, running, or ended with its record.", of_run()),
            Does::Watch,
        ),
        (changes(cancel, None), Does::Cancel),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method(name: &str) -> Method {
        Method {
            name: name.into(),
            summary: "x".into(),
            changes: true,
            starts_run: false,
            takes: json!({}),
            gives: json!({}),
        }
    }

    /// Whether a tool only reads is said in two places: here, and by the request it makes.
    #[test]
    fn tools_that_only_read_are_those_whose_requests_change_nothing() {
        let list = DocKind { kind: "a list".into(), summary: "x".into(), edit: json!({}), body: json!({}) };
        let given = json!({ "doc": "d", "kind": "k", "path": "p", "edits": [], "op": "o", "run": "r" });
        for (tool, does) in tools_of(&[list], &[method("poke")], true) {
            let request = match &does {
                Does::Ops => Request::Ops { filter: OpsFilter::default() },
                Does::App { method, .. } => Request::AppCall { method: method.clone(), body: Value::Null },
                does => request(does, given.clone()).unwrap(),
            };
            assert_eq!(tool.read_only, !request.changes(), "{}", tool.name);
            assert_eq!(tool.name, tool_name(&tool.name));
        }
    }

    #[test]
    fn every_name_is_there_once() {
        let kind = DocKind { kind: "list".into(), summary: "x".into(), edit: json!({}), body: json!({}) };
        let tools = tools_of(&[kind], &[method("list.edit"), method("run"), method("list edit")], false);
        let names: Vec<&str> = tools.iter().map(|(t, _)| t.name.as_str()).collect();
        assert_eq!(names[names.len() - 3..], ["list_edit_2", "run", "list_edit_3"]);
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
    }
}
