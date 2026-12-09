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
pub fn attach(
    editor: &Entity<CodeView>,
    language: CodeLanguage,
    root: &Path,
    name: &str,
    vocabulary: Vocabulary,
    cx: &mut App,
) {
    attach_with(editor, language, root, name, vocabulary, "", cx);
}

/// [`attach`], with `prelude` before the text where only ty sees it: the names the area is
/// given (`import polars as pl\ndf: pl.DataFrame\n`). Ends with a newline.
pub fn attach_with(
    editor: &Entity<CodeView>,
    language: CodeLanguage,
    root: &Path,
    name: &str,
    vocabulary: Vocabulary,
    prelude: &str,
    cx: &mut App,
) {
    // kitchen's own completions first (any language, with or without a server); ty, when it
    // starts, joins them
    let words = match language {
        CodeLanguage::Python => Vocabulary::python().with(vocabulary.clone()),
        _ => vocabulary.clone(),
    };
    complete::attach(editor, Rc::new(words), cx);
    if language != CodeLanguage::Python {
        return;
    }
    let tools = python_tools::current();
    let Some(program) = tools.ty_server.then(|| python_tools::find(PyTool::Ty)).flatten() else { return };
    let path: PathBuf = root.join(format!("{name}.py"));
    let uri = crate::lsp::uri(&path);
    let prelude: std::sync::Arc<str> = prelude.into();
    let text = format!("{prelude}{}", editor.read(cx).text(cx));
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
            connect(&editor, client, uri, Rc::new(Vocabulary::python().with(vocabulary)), prelude, cx);
        });
    })
    .detach();
}

fn connect(
    editor: &Entity<CodeView>,
    client: Arc<LspClient>,
    uri: String,
    vocabulary: Rc<Vocabulary>,
    prelude: Arc<str>,
    cx: &mut App,
) {
    let (app, app_hover) = complete::app_providers(vocabulary);
    let provider =
        Rc::new(ServerProvider { client: client.clone(), uri: uri.clone(), app, app_hover, prelude: prelude.clone() });
    let input = editor.read(cx).editor().clone();
    input.update(cx, |ed, _| {
        let lsp = ed.lsp_mut();
        lsp.completion_provider = Some(provider.clone());
        lsp.hover_provider = Some(provider.clone());
        lsp.definition_provider = Some(provider);
    });
    // Each edit reaches the server
    cx.subscribe(editor, move |_, e: &CodeChanged, cx| {
        let (c, u, t) = (client.clone(), uri.clone(), format!("{prelude}{}", e.0));
        cx.background_executor()
            .spawn(async move {
                let _ = c.sync(&u, &t);
            })
            .detach();
    })
    .detach();
}

/// ty is on in Python tools but not found (looked up at most every few seconds: a render asks).
pub fn ty_missing() -> bool {
    use std::time::Duration;
    // web_time: std::time::Instant panics in a browser page
    use web_time::Instant;
    static SEEN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let Ok(mut seen) = SEEN.lock() else { return false };
    if let Some((at, missing)) = *seen
        && at.elapsed() < Duration::from_secs(5)
    {
        return missing;
    }
    let missing = python_tools::current().ty_server && python_tools::find(PyTool::Ty).is_none();
    *seen = Some((Instant::now(), missing));
    missing
}

/// A code area's line when ty is missing: what is off, and Install… (Programs › Language
/// servers). `None` when ty is there or off.
pub fn missing_row(id: &'static str) -> Option<gpui_kit::AnyElement> {
    use gpui_kit::component::button::Button;
    use gpui_kit::component::{Sizable as _, h_flex};
    use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _, px};
    use kitchen_ui::theme::{self, color};
    ty_missing().then(|| {
        h_flex()
            .flex_none()
            .gap(px(theme::SM))
            .px(px(theme::SM))
            .py(px(2.))
            .text_xs()
            .text_color(color::warning())
            .child("ty not found: completions and hover are off.")
            .child(
                Button::new(id).xsmall().outline().label("Install…").tooltip("Programs › Language servers").on_click(
                    |_, window, cx| {
                        window.dispatch_action(Box::new(kitchen_shell::RunCommand { id: "shell.programs".into() }), cx)
                    },
                ),
            )
            .into_any_element()
    })
}
