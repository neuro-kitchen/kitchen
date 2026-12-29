//! An MCP client at a small runtime, through pipes in memory: what an agent sees of an app with a
//! kind of document, two calls of its own and one op.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kitchen_client::{
    Caller, Cancel, DocKind, Document, Job, Kind, Local, Method, Produced, Reply, Runner, Runtime as _, RuntimeError,
};
use kitchen_contract::{Catalog, Format, OpSpec, PortSpec, Type};
use kitchen_mcp::{RuntimeTools, serve_io};
use rmcp::model::{CallToolRequestParams, Tool};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::{Value, json};

/// A list of texts, a line each. An edit is `{"add": text}`, which makes the item's place.
struct Lists;

impl Kind for Lists {
    fn describe(&self) -> DocKind {
        DocKind {
            kind: "list".into(),
            summary: "A list of texts".into(),
            edit: json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "oneOf": [{ "$ref": "#/$defs/Add" }],
                "$defs": {
                    "Add": { "type": "object", "properties": { "add": { "type": "string" } }, "required": ["add"] },
                },
            }),
            body: json!({ "type": "object" }),
        }
    }

    fn open(&self, path: &Path) -> Reply<Box<dyn Document>> {
        let read = std::fs::read_to_string(path).map_err(|e| RuntimeError::NotFound(e.to_string()))?;
        let items: Vec<String> = read.lines().map(String::from).collect();
        Ok(Box::new(List { path: path.into(), saved: items.clone(), states: vec![items], at: 0, by: Vec::new() }))
    }
}

struct List {
    path: PathBuf,
    saved: Vec<String>,
    /// Every state, the one now at `at`.
    states: Vec<Vec<String>>,
    at: usize,
    /// Who made each edit so far.
    by: Vec<Caller>,
}

impl Document for List {
    fn body(&self) -> Reply<Value> {
        Ok(json!({ "items": self.states[self.at], "by": self.by }))
    }

    fn apply(&mut self, caller: &Caller, edits: &[Value]) -> Reply<Vec<Value>> {
        let mut next = self.states[self.at].clone();
        let mut made = Vec::new();
        for edit in edits {
            let text = edit["add"].as_str().ok_or_else(|| RuntimeError::Invalid(format!("not an edit: {edit}")))?;
            next.push(text.into());
            made.push(json!({ "place": next.len() }));
        }
        self.states.truncate(self.at + 1);
        self.states.push(next);
        self.at += 1;
        self.by.push(caller.clone());
        Ok(made)
    }

    fn undo(&mut self) -> bool {
        let there = self.at > 0;
        self.at -= usize::from(there);
        there
    }

    fn redo(&mut self) -> bool {
        let there = self.at + 1 < self.states.len();
        self.at += usize::from(there);
        there
    }

    fn history(&self) -> (bool, bool) {
        (self.at > 0, self.at + 1 < self.states.len())
    }

    fn unsaved(&self) -> bool {
        self.states[self.at] != self.saved
    }

    fn save(&mut self) -> Reply<()> {
        self.saved = self.states[self.at].clone();
        std::fs::write(&self.path, self.saved.join("\n")).map_err(|e| RuntimeError::Io(e.to_string()))
    }

    fn discard(&mut self) -> Reply<()> {
        (self.states, self.at) = (vec![self.saved.clone()], 0);
        Ok(())
    }
}

/// `list.count` takes an object, `list.wipe` changes something and takes a text.
struct App;

impl Runner for App {
    fn run(&self, job: &Job, _: &Cancel, _: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String> {
        let path = job.out_dir.join("copy.raw");
        std::fs::copy(&job.inputs["note"], &path).map_err(|e| e.to_string())?;
        Ok(vec![Produced { name: "copy".into(), path, ty: Type::new("note"), format: Format::parse("raw")? }])
    }

    fn methods(&self) -> Vec<Method> {
        let method = |name: &str, changes: bool, takes: Value| Method {
            name: name.into(),
            summary: format!("Does {name}"),
            changes,
            starts_run: false,
            takes,
            gives: json!({ "type": "integer" }),
        };
        let count = json!({ "type": "object", "properties": { "of": { "type": "string" } } });
        vec![method("list.count", false, count), method("list.wipe", true, json!({ "type": "string" }))]
    }

    fn app_call(&self, _: &Path, method: &str, body: Value) -> Result<Value, RuntimeError> {
        match (method, body.as_str(), body["of"].as_str()) {
            ("list.count", _, Some(of)) => Ok(json!(of.len())),
            ("list.wipe", Some(what), _) => Ok(json!({ "wiped": what })),
            _ => Err(RuntimeError::Invalid(format!("{method} does not take {body}"))),
        }
    }
}

type Client = RunningService<RoleClient, ()>;

struct Desk {
    local: Arc<Local>,
    folder: PathBuf,
}

impl Desk {
    fn new() -> Self {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let name = format!("kitchen-mcp-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("fruit.list"), "apple\npear").unwrap();
        let mut catalog = Catalog::new([Type::new("note")]);
        let copy = OpSpec::new("app:copy", "Copy");
        catalog.add(copy.input(PortSpec::new("note", "note")).output(PortSpec::new("copy", "note"))).unwrap();
        let local = Local::new("app", catalog, &folder, Arc::new(App), 1).unwrap().with_kind(Arc::new(Lists));
        Self { local: Arc::new(local), folder }
    }

    /// An agent of Ana's, connected.
    async fn agent(&self) -> Client {
        let server = RuntimeTools::new(self.local.clone(), "ana").unwrap().server("app", "1.2.3", "Keeps lists.");
        let (near, far) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let (read, write) = tokio::io::split(far);
            serve_io(server, read, write).await
        });
        ().serve(near).await.unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// What the tool `name` answers, or its sentence when it refuses.
async fn call(client: &Client, name: &'static str, arguments: Value) -> Result<Value, String> {
    let arguments = arguments.as_object().cloned().unwrap_or_default();
    let answer = client.call_tool(CallToolRequestParams::new(name).with_arguments(arguments)).await.unwrap();
    if answer.is_error == Some(true) {
        return Err(answer.content[0].as_text().unwrap().text.clone());
    }
    Ok(answer.structured_content.unwrap())
}

fn tool<'a>(tools: &'a [Tool], name: &str) -> &'a Tool {
    tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no tool {name}"))
}

/// Every `$ref` in `schema` leads to something in `root`.
fn check_references(root: &Value, schema: &Value) {
    match schema {
        Value::Object(fields) => {
            if let Some(to) = fields.get("$ref").and_then(Value::as_str) {
                let there = to.strip_prefix('#').and_then(|p| root.pointer(p));
                assert!(there.is_some(), "{to} leads nowhere in {root}");
            }
            fields.values().for_each(|v| check_references(root, v));
        }
        Value::Array(items) => items.iter().for_each(|v| check_references(root, v)),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tools_are_what_the_runtime_says_of_itself() {
    let desk = Desk::new();
    let agent = desk.agent().await;
    let server = agent.peer_info().expect("the server says who it is");
    let told = serde_json::to_value(&*server).unwrap();
    assert_eq!((&told["serverInfo"]["name"], &told["serverInfo"]["version"]), (&json!("app"), &json!("1.2.3")));
    let instructions = told["instructions"].as_str().unwrap();
    assert!(instructions.starts_with("Keeps lists.") && instructions.contains("`list_edit`"), "{instructions}");

    let tools = agent.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        [
            "docs",
            "doc_open",
            "doc_get",
            "list_edit",
            "doc_undo",
            "doc_redo",
            "doc_save",
            "doc_discard",
            "doc_close",
            "sources",
            "source_describe",
            "ops",
            "run",
            "run_watch",
            "run_cancel",
            "methods",
            "list_count",
            "list_wipe",
        ]
    );
    for t in &tools {
        // An object at the root, with nothing there that agents' tools do not take
        let schema = Value::Object((*t.input_schema).clone());
        assert_eq!(schema["type"], "object", "{}", t.name);
        assert!(schema["properties"].is_object(), "{}", t.name);
        assert!(["oneOf", "anyOf", "allOf", "$ref", "$schema"].iter().all(|k| schema.get(k).is_none()), "{}", t.name);
        check_references(&schema, &schema);
        assert!(t.description.as_ref().is_some_and(|d| !d.is_empty()), "{}", t.name);
    }
    let reads: Vec<&str> = tools
        .iter()
        .filter(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true))
        .map(|t| t.name.as_ref())
        .collect();
    let changing = ["list_edit", "doc_undo", "doc_redo", "doc_save", "doc_discard", "run", "run_cancel", "list_wipe"];
    assert!(names.iter().all(|n| reads.contains(n) != changing.contains(n)), "{reads:?}");
    let destroys = |name: &str| tool(&tools, name).annotations.as_ref().unwrap().destructive_hint;
    assert_eq!((destroys("doc_discard"), destroys("list_edit")), (Some(true), Some(false)));
    agent.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_opens_edits_undoes_and_saves() {
    let desk = Desk::new();
    let agent = desk.agent().await;
    let open = json!({ "kind": "list", "path": "fruit.list" });
    let opened = call(&agent, "doc_open", open.clone()).await.unwrap();
    let doc = opened["info"]["doc"].clone();
    assert_eq!(opened["body"]["items"], json!(["apple", "pear"]));

    let edits = json!([{ "add": "fig" }, { "add": "plum" }]);
    let applied = call(&agent, "list_edit", json!({ "doc": doc, "edits": edits, "if_revision": 0 })).await.unwrap();
    assert_eq!(applied["made"], json!([{ "place": 3 }, { "place": 4 }]));

    // Refused whole, in the kind's own words
    let bad = json!({ "doc": doc, "edits": [{ "add": "kiwi" }, { "take": 1 }] });
    assert_eq!(call(&agent, "list_edit", bad).await, Err(r#"not an edit: {"take":1}"#.into()));
    let old = json!({ "doc": doc, "edits": [{ "add": "kiwi" }], "if_revision": 0 });
    assert!(call(&agent, "list_edit", old).await.is_err(), "the document moved on");
    let misspelt = json!({ "doc": doc, "edits": [{ "add": "kiwi" }], "revision": 0 });
    let why = call(&agent, "list_edit", misspelt).await.unwrap_err();
    assert!(why.contains("\"revision\"") && why.contains("if_revision"), "{why}");

    let undone = call(&agent, "doc_undo", json!({ "doc": doc })).await.unwrap();
    assert_eq!(undone["body"]["items"], json!(["apple", "pear"]));
    let redone = call(&agent, "doc_redo", json!({ "doc": doc })).await.unwrap();
    assert_eq!(redone["body"]["items"], json!(["apple", "pear", "fig", "plum"]));
    assert_eq!(redone["body"]["by"], json!([{ "by": "ana", "via": "mcp" }]));

    let file = desk.folder.join("fruit.list");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "apple\npear", "nothing is written before a save");
    assert_eq!(call(&agent, "doc_save", json!({ "doc": doc })).await.unwrap()["info"]["unsaved"], json!(false));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "apple\npear\nfig\nplum");

    call(&agent, "list_edit", json!({ "doc": doc, "edits": [{ "add": "kiwi" }] })).await.unwrap();
    let discarded = call(&agent, "doc_discard", json!({ "doc": doc })).await.unwrap();
    assert_eq!(discarded["body"]["items"], json!(["apple", "pear", "fig", "plum"]));

    // The agent goes: what it had open is closed
    agent.cancel().await.unwrap();
    let ben = Caller::new("ben", "app");
    for _ in 0..500 {
        if desk.local.docs(&ben).unwrap().is_empty() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the document stayed open");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_makes_the_apps_own_calls_and_runs_an_op() {
    let desk = Desk::new();
    let agent = desk.agent().await;
    // An answer that is no object comes in one, and a body that is none goes under `body`
    assert_eq!(call(&agent, "list_count", json!({ "of": "pear" })).await, Ok(json!({ "answer": 4 })));
    assert_eq!(call(&agent, "list_wipe", json!({ "body": "all" })).await, Ok(json!({ "wiped": "all" })));
    assert_eq!(call(&agent, "list_wipe", json!({})).await, Err("`body` is missing".into()));

    let note = json!({ "by": "path", "path": "fruit.list", "type": "note", "format": "raw" });
    let started = call(&agent, "run", json!({ "op": "app:copy", "inputs": { "note": note } })).await.unwrap();
    let run = started["runs"][0].clone();
    for _ in 0..500 {
        let state = call(&agent, "run_watch", json!({ "run": run })).await.unwrap();
        if state["state"] == "ended" {
            assert_eq!(state["record"]["via"], "mcp", "{state}");
            assert!(state["record"]["outputs"]["copy"].is_string(), "{state}");
            return agent.cancel().await.map(|_| ()).unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the run never ended");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_outside_the_folder_is_named() {
    let desk = Desk::new();
    let agent = desk.agent().await;
    for path in ["/etc/hostname", "../x.list", ".app/runs"] {
        let why = call(&agent, "doc_open", json!({ "kind": "list", "path": path })).await.unwrap_err();
        assert!(why.contains(path), "{why}");
    }
    let why = call(&agent, "doc_get", json!({ "doc": "none" })).await.unwrap_err();
    assert!(why.contains("none"), "{why}");
    assert!(call(&agent, "doc_get", json!({})).await.unwrap_err().contains("`doc`"));
}
