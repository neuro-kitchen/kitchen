//! A language server for the open Python script (Settings › Python tools): ty's (`ty server`:
//! type problems as you type, hover with types and docs, completions from the installed packages,
//! go to definition) and ruff's (`ruff server`: lint problems). One server process per tool and
//! folder, spoken to in LSP over its stdin and stdout (JSON-RPC, `Content-Length` frames), the
//! whole text sent on each change. Its answers join the app's own: completions are the app's
//! vocabulary and the server's, hover and definitions the server's when it has them. Desktop only
//! (a browser runs no programs).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use gpui_kit::component::input::{CompletionProvider, DefinitionProvider, HoverProvider, Rope};
use gpui_kit::{App, Task, Window};
use lsp_types::{CompletionContext, CompletionResponse, GotoDefinitionResponse, Hover, LocationLink};
use serde_json::{Value, json};

/// How long a request waits for its answer.
const WAIT: Duration = Duration::from_secs(5);

/// A problem the server published: its line (1-based) and what it says.
pub type Problem = (usize, String);

/// One running server.
pub struct LspClient {
    /// `ty` or `ruff`, for the problems' prefix.
    name: &'static str,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    next: AtomicI64,
    waiting: Arc<Mutex<HashMap<i64, Sender<Result<Value, String>>>>>,
    /// Each open document's text version.
    versions: Mutex<HashMap<String, (i32, String)>>,
    /// Problems the server published, by document; read with [`Self::problems`].
    problems: Arc<Mutex<HashMap<String, Vec<Problem>>>>,
    /// Told each time problems arrive (the document's uri).
    published: Mutex<Option<Receiver<String>>>,
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.notify("exit", Value::Null);
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
        }
    }
}

/// The `file://` uri of `path`.
pub fn uri(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    if p.starts_with('/') { format!("file://{p}") } else { format!("file:///{p}") }
}

/// LSP's position (line, UTF-16 column) of byte `offset` in `text`.
pub fn position(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() as u32;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].encode_utf16().count() as u32)
}

impl LspClient {
    /// Starts `program args…` for the folder `root` and initialises it.
    pub fn start(name: &'static str, program: &Path, args: &[&str], root: &Path) -> Result<Arc<Self>> {
        let mut child = Command::new(program)
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("{}", program.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
        let (tell, published) = channel();
        let client = Arc::new(Self {
            name,
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            next: AtomicI64::new(1),
            waiting: Arc::default(),
            versions: Mutex::default(),
            problems: Arc::default(),
            published: Mutex::new(Some(published)),
        });
        let (waiting, problems, me) = (client.waiting.clone(), client.problems.clone(), Arc::downgrade(&client));
        std::thread::Builder::new().name(format!("{name}-lsp")).spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Some(msg) = read_message(&mut reader) {
                match (msg.get("id").cloned(), msg.get("method").and_then(Value::as_str)) {
                    // An answer to one of ours
                    (Some(Value::Number(id)), None) => {
                        let id = id.as_i64().unwrap_or_default();
                        if let Some(tx) = waiting.lock().ok().and_then(|mut w| w.remove(&id)) {
                            let answer = match msg.get("error") {
                                Some(e) => Err(e["message"].as_str().unwrap_or("error").to_string()),
                                None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                            };
                            let _ = tx.send(answer);
                        }
                    }
                    // A request of the server's (configuration, registrations): answered empty
                    (Some(id), Some(method)) => {
                        let result = if method == "workspace/configuration" {
                            Value::Array(vec![Value::Null; msg["params"]["items"].as_array().map_or(1, Vec::len)])
                        } else {
                            Value::Null
                        };
                        if let Some(c) = me.upgrade() {
                            let _ = c.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
                        }
                    }
                    (None, Some("textDocument/publishDiagnostics")) => {
                        let uri = msg["params"]["uri"].as_str().unwrap_or_default().to_string();
                        let list = diagnostics(&msg["params"]["diagnostics"]);
                        if let Ok(mut p) = problems.lock() {
                            p.insert(uri.clone(), list);
                        }
                        let _ = tell.send(uri);
                    }
                    _ => {}
                }
            }
        })?;
        let root_uri = uri(root);
        client.request_blocking(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": [{"uri": root_uri, "name": root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()}],
                "capabilities": {
                    "textDocument": {
                        "synchronization": {"didSave": true},
                        "publishDiagnostics": {},
                        "hover": {"contentFormat": ["markdown", "plaintext"]},
                        "completion": {"completionItem": {"snippetSupport": false, "documentationFormat": ["markdown", "plaintext"]}},
                        "definition": {"linkSupport": true}
                    },
                    "workspace": {"configuration": true, "workspaceFolders": true}
                }
            }),
        )?;
        client.notify("initialized", json!({}))?;
        Ok(client)
    }

    /// Takes the channel told when problems arrive (once: the workspace listens).
    pub fn take_published(&self) -> Option<Receiver<String>> {
        self.published.lock().ok()?.take()
    }

    /// The problems published for `uri`, each prefixed with the server's name.
    pub fn problems(&self, uri: &str) -> Vec<Problem> {
        let p = self.problems.lock().map(|p| p.get(uri).cloned().unwrap_or_default()).unwrap_or_default();
        p.into_iter().map(|(l, m)| (l, format!("{} {m}", self.name))).collect()
    }

    fn send(&self, msg: &Value) -> Result<()> {
        let body = msg.to_string();
        let mut w = self.stdin.lock().map_err(|_| anyhow!("lsp: stdin poisoned"))?;
        write!(w, "Content-Length: {}\r\n\r\n{body}", body.len())?;
        w.flush()?;
        Ok(())
    }

    /// Sends notification `method`.
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    /// Sends request `method` and waits for its answer (call it off the UI thread).
    pub fn request_blocking(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.waiting.lock().map_err(|_| anyhow!("lsp: poisoned"))?.insert(id, tx);
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        match rx.recv_timeout(WAIT) {
            Ok(answer) => answer.map_err(|e| anyhow!("{method}: {e}")),
            Err(_) => {
                let _ = self.waiting.lock().map(|mut w| w.remove(&id));
                Err(anyhow!("{method}: no answer"))
            }
        }
    }

    /// Tells the server `uri` holds `text` (opens it the first time, then sends changes).
    pub fn sync(&self, uri: &str, text: &str) -> Result<()> {
        let mut v = self.versions.lock().map_err(|_| anyhow!("lsp: poisoned"))?;
        match v.get_mut(uri) {
            Some((_, old)) if old == text => Ok(()),
            Some((version, old)) => {
                *version += 1;
                *old = text.to_string();
                let version = *version;
                drop(v);
                self.notify(
                    "textDocument/didChange",
                    json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}),
                )
            }
            None => {
                v.insert(uri.to_string(), (1, text.to_string()));
                drop(v);
                self.notify(
                    "textDocument/didOpen",
                    json!({"textDocument": {"uri": uri, "languageId": "python", "version": 1, "text": text}}),
                )
            }
        }
    }

    /// Tells the server `uri` was saved.
    pub fn saved(&self, uri: &str) -> Result<()> {
        self.notify("textDocument/didSave", json!({"textDocument": {"uri": uri}}))
    }

    /// A request at byte `offset` of `text` (the document synced first).
    fn at(&self, method: &str, uri: &str, text: &str, offset: usize, extra: Value) -> Result<Value> {
        self.sync(uri, text)?;
        let (line, character) = position(text, offset);
        let mut params = json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}});
        if let (Value::Object(p), Value::Object(e)) = (&mut params, extra) {
            p.extend(e);
        }
        self.request_blocking(method, params)
    }
}

/// One message from the server: headers, a blank line, then `Content-Length` bytes of JSON.
fn read_message(r: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0u8; len?];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// A `publishDiagnostics` list as problems (line 1-based, `severity[code] message`).
pub fn diagnostics(list: &Value) -> Vec<Problem> {
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|d| {
                    let line = d["range"]["start"]["line"].as_u64()? as usize + 1;
                    let code = match &d["code"] {
                        Value::String(c) => format!("[{c}]"),
                        Value::Number(n) => format!("[{n}]"),
                        _ => String::new(),
                    };
                    let severity = match d["severity"].as_u64() {
                        Some(1) => "error",
                        Some(2) => "warning",
                        _ => "note",
                    };
                    Some((line, format!("{severity}{code} {}", d["message"].as_str().unwrap_or(""))))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The servers of a process, one per tool and folder (started on first use, kept while it runs).
#[derive(Default)]
pub struct Servers {
    running: HashMap<(&'static str, PathBuf), Arc<LspClient>>,
    /// Folders a server would not start in (not tried again).
    failed: Vec<(&'static str, PathBuf)>,
}

impl Servers {
    /// The server `name` (`ty`, `ruff`, `rust-analyzer`) for `root`, started with `program args`.
    pub fn get(&mut self, name: &'static str, program: &Path, args: &[&str], root: &Path) -> Option<Arc<LspClient>> {
        let key = (name, root.to_path_buf());
        if let Some(c) = self.running.get(&key) {
            return Some(c.clone());
        }
        if self.failed.contains(&key) {
            return None;
        }
        match LspClient::start(name, program, args, root) {
            Ok(c) => {
                self.running.insert(key, c.clone());
                Some(c)
            }
            Err(_) => {
                self.failed.push(key);
                None
            }
        }
    }
}

/// The editor's providers over ty's server for the script at `uri`, joined with the app's own
/// (`app`: completions and hover from the vocabulary).
pub struct ServerProvider {
    pub client: Arc<LspClient>,
    pub uri: String,
    pub app: Rc<dyn CompletionProvider>,
    pub app_hover: Rc<dyn HoverProvider>,
    /// Lines the server sees before the area's text and the user does not (`df: pl.DataFrame`):
    /// names the area is given. Empty for a file.
    pub prelude: Arc<str>,
}

impl ServerProvider {
    /// What the server sees: the prelude, then `text`; `offset` moved past the prelude.
    fn seen(&self, text: &Rope, offset: usize) -> (String, usize) {
        (format!("{}{}", self.prelude, text), self.prelude.len() + offset)
    }

    /// The prelude's lines, taken off a range the server gave.
    fn shift(&self) -> u32 {
        self.prelude.matches('\n').count() as u32
    }
}

/// `range` (a server's, in the text with the prelude) in the area's own lines.
fn unshift(range: &mut lsp_types::Range, lines: u32) {
    range.start.line = range.start.line.saturating_sub(lines);
    range.end.line = range.end.line.saturating_sub(lines);
}

impl CompletionProvider for ServerProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let own = self.app.completions(text, offset, trigger.clone(), window, cx);
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        let theirs = cx.background_executor().spawn(async move {
            let trigger = serde_json::to_value(&trigger).unwrap_or(Value::Null);
            client.at("textDocument/completion", &uri, &text, offset, json!({"context": trigger}))
        });
        cx.spawn(async move |_| {
            let mut items = match own.await {
                Ok(CompletionResponse::Array(a)) => a,
                Ok(CompletionResponse::List(l)) => l.items,
                Err(_) => Vec::new(),
            };
            if let Ok(v) = theirs.await
                && let Ok(r) = serde_json::from_value::<CompletionResponse>(v)
            {
                let have: std::collections::HashSet<String> = items.iter().map(|i| i.label.clone()).collect();
                let mut more = match r {
                    CompletionResponse::Array(a) => a,
                    CompletionResponse::List(l) => l.items,
                };
                if lines > 0 {
                    for item in &mut more {
                        match &mut item.text_edit {
                            Some(lsp_types::CompletionTextEdit::Edit(e)) => unshift(&mut e.range, lines),
                            Some(lsp_types::CompletionTextEdit::InsertAndReplace(e)) => {
                                unshift(&mut e.insert, lines);
                                unshift(&mut e.replace, lines);
                            }
                            None => {}
                        }
                    }
                }
                items.extend(more.into_iter().filter(|i| !have.contains(&i.label)));
            }
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        self.app.is_completion_trigger(offset, new_text, cx)
    }
}

impl HoverProvider for ServerProvider {
    fn hover(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
        let own = self.app_hover.hover(text, offset, window, cx);
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        let theirs = cx
            .background_executor()
            .spawn(async move { client.at("textDocument/hover", &uri, &text, offset, json!({})) });
        cx.spawn(async move |_| {
            if let Ok(v) = theirs.await
                && let Ok(Some(mut h)) = serde_json::from_value::<Option<Hover>>(v)
            {
                if let Some(r) = &mut h.range {
                    unshift(r, lines);
                }
                return Ok(Some(h));
            }
            own.await
        })
    }
}

impl DefinitionProvider for ServerProvider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let ((text, offset), lines) = (self.seen(text, offset), self.shift());
        let (client, uri) = (self.client.clone(), self.uri.clone());
        cx.background_executor().spawn(async move {
            let v = client.at("textDocument/definition", &uri, &text, offset, json!({}))?;
            let mut links = match serde_json::from_value::<Option<GotoDefinitionResponse>>(v)? {
                None => Vec::new(),
                Some(GotoDefinitionResponse::Link(links)) => links,
                Some(GotoDefinitionResponse::Scalar(l)) => vec![link(l)],
                Some(GotoDefinitionResponse::Array(ls)) => ls.into_iter().map(link).collect(),
            };
            // Places in the area itself: in its own lines (the prelude is not shown)
            for l in &mut links {
                if l.target_uri.as_str() == uri {
                    unshift(&mut l.target_range, lines);
                    unshift(&mut l.target_selection_range, lines);
                }
            }
            Ok(links)
        })
    }
}

fn link(l: lsp_types::Location) -> LocationLink {
    LocationLink {
        origin_selection_range: None,
        target_uri: l.uri,
        target_range: l.range,
        target_selection_range: l.range,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_positions_and_diagnostics() {
        let body = r#"{"jsonrpc":"2.0","id":1,"result":null}"#;
        let framed = format!("Content-Length: {}\r\nContent-Type: x\r\n\r\n{body}", body.len());
        let msg = read_message(&mut std::io::Cursor::new(framed)).expect("one message");
        assert_eq!(msg["id"], 1);
        assert_eq!(position("ab\nαβc", 3 + 4), (1, 2), "UTF-16 columns");
        let d = json!([{"range": {"start": {"line": 4, "character": 0}}, "severity": 1, "code": "unresolved-reference",
                        "message": "Name `x` used when not defined"}]);
        assert_eq!(diagnostics(&d), vec![(5, "error[unresolved-reference] Name `x` used when not defined".into())]);
        assert_eq!(uri(Path::new("/s/a.py")), "file:///s/a.py");
    }
}
