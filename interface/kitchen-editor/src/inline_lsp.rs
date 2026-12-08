//! A language server for a code area outside the Code workspace (a table's code box, a
//! cell): its text is shown to ty as a file that is not on disk (`<root>/<name>.py`), kept in
//! step as it is typed; ty's completions, hover and definitions join the area's. Started off
//! the UI thread; nothing when ty is off or missing (Programs › Language servers says so).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::{App, Entity};
use kitchen_services::python_tools::{self, PyTool};
use kitchen_ui::widgets::{CodeChanged, CodeLanguage, CodeView};

use crate::complete::{self, Vocabulary};
use crate::lsp::{LspClient, ServerProvider, Servers};

/// The servers of the process, one per tool and folder (the Code workspace's are its own).
pub fn shared_servers() -> Arc<Mutex<Servers>> {
    static S: OnceLock<Arc<Mutex<Servers>>> = OnceLock::new();
    S.get_or_init(Arc::default).clone()
}

/// Shows `editor` (Python) to ty as `root/<name>.py`, with `vocabulary`'s names besides ty's.
pub fn attach(editor: &Entity<CodeView>, language: CodeLanguage, root: &Path, name: &str, vocabulary: Vocabulary, cx: &mut App) {
    if language != CodeLanguage::Python {
        return;
    }
    let tools = python_tools::current();
    let Some(program) = tools.ty_server.then(|| python_tools::find(PyTool::Ty)).flatten() else { return };
    let path: PathBuf = root.join(format!("{name}.py"));
    let uri = crate::lsp::uri(&path);
    let text = editor.read(cx).text(cx);
    let (root, u) = (root.to_path_buf(), uri.clone());
    let started = cx.background_executor().spawn(async move {
        let _ = std::fs::create_dir_all(&root);
        let c = shared_servers().lock().ok()?.get("ty", &program, &["server"], &root)?;
        c.sync(&u, &text).ok()?;
        Some(c)
    });
    let weak = editor.downgrade();
    cx.spawn(async move |cx| {
        let Some(client) = started.await else { return };
        let _ = cx.update(|cx| {
            let Some(editor) = weak.upgrade() else { return };
            connect(&editor, client, uri, Rc::new(Vocabulary::python().with(vocabulary)), cx);
        });
    })
    .detach();
}

fn connect(editor: &Entity<CodeView>, client: Arc<LspClient>, uri: String, vocabulary: Rc<Vocabulary>, cx: &mut App) {
    let (app, app_hover) = complete::app_providers(vocabulary);
    let provider = Rc::new(ServerProvider { client: client.clone(), uri: uri.clone(), app, app_hover });
    let input = editor.read(cx).editor().clone();
    input.update(cx, |ed, _| {
        let lsp = ed.lsp_mut();
        lsp.completion_provider = Some(provider.clone());
        lsp.hover_provider = Some(provider.clone());
        lsp.definition_provider = Some(provider);
    });
    // Each edit reaches the server
    cx.subscribe(editor, move |_, e: &CodeChanged, cx| {
        let (c, u, t) = (client.clone(), uri.clone(), e.0.clone());
        cx.background_executor().spawn(async move {
            let _ = c.sync(&u, &t);
        })
        .detach();
    })
    .detach();
}
