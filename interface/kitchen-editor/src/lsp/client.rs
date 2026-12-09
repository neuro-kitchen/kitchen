//! One running server: started for a folder, initialised, then spoken to in LSP (JSON-RPC in
//! `Content-Length` frames); its answers wait on a channel, its problems are kept by document.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use serde_json::{Value, json};

use super::{Problem, position, uri};

/// How long a request waits for its answer.
const WAIT: Duration = Duration::from_secs(5);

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

impl LspClient {
    /// `ty`, `ruff`, `rust-analyzer`.
    pub fn name(&self) -> &'static str {
        self.name
    }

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
    pub(crate) fn at(&self, method: &str, uri: &str, text: &str, offset: usize, extra: Value) -> Result<Value> {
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
pub(super) fn read_message(r: &mut impl BufRead) -> Option<Value> {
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
