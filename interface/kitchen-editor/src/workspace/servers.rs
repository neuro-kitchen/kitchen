//! The language servers of the open script: started off the UI thread for its folder; ty's and
//! rust-analyzer's answers join the editor's completions, hover and definitions, and every
//! server's problems its marks.

use super::*;

impl CodeWorkspace {
    /// Shows a Python script to ty's and ruff's language servers when Settings › Python tools has
    /// them on (desktop): started off the UI thread for the script's folder, then ty's answers
    /// join the editor's completions, hover and definitions, and both servers' problems its marks.
    pub(super) fn attach_servers(&mut self, s: &Script, text: &str, editor: &Entity<CodeView>, cx: &mut Context<Self>) {
        self.attached.clear();
        self.missing_servers.clear();
        if cfg!(target_family = "wasm") || !matches!(s.language, CodeLanguage::Python | CodeLanguage::Rust) {
            return;
        }
        use kitchen_services::python_tools::{self, PyTool};
        let tools = python_tools::current();
        let mut wanted: Vec<(&'static str, PathBuf, &'static [&'static str])> = Vec::new();
        if s.language == CodeLanguage::Python {
            if tools.ty_server
                && let Some(p) = python_tools::find(PyTool::Ty)
            {
                wanted.push(("ty", p, &["server"]));
            }
            if tools.ruff_server
                && let Some(p) = python_tools::find(PyTool::Ruff)
            {
                wanted.push(("ruff", p, &["server"]));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ext = if s.language == CodeLanguage::Python { "py" } else { "rs" };
            self.missing_servers = crate::language_servers::missing_for(ext);
            if s.language == CodeLanguage::Rust
                && let Some(p) = crate::language_servers::find("rust-analyzer")
            {
                wanted.push(("rust-analyzer", p, &[]));
            }
        }
        let Some(root) = s.path.parent().map(Path::to_path_buf) else { return };
        for (name, program, args) in wanted {
            let (servers, root, path, text) = (self.servers.clone(), root.clone(), s.path.clone(), text.to_string());
            let (editor, vocabulary) = (editor.downgrade(), self.words_for(s.language));
            cx.spawn(async move |this, cx| {
                let uri = crate::lsp::uri(&path);
                let u = uri.clone();
                let started = cx
                    .background_spawn(async move {
                        let c = servers.lock().ok()?.get(name, &program, args, &root)?;
                        c.sync(&u, &text).ok()?;
                        Some(c)
                    })
                    .await;
                let Some(client) = started else { return };
                let shown = this.update(cx, |w, cx| {
                    if w.selected().map(|s| &s.path) != Some(&path) {
                        return false;
                    }
                    w.attached.push(client.clone());
                    // The server that completes and explains (ruff only marks problems)
                    if matches!(name, "ty" | "rust-analyzer")
                        && let Some(editor) = editor.upgrade()
                    {
                        let (app, app_hover) = complete::app_providers(vocabulary.clone());
                        let provider = Rc::new(crate::lsp::ServerProvider {
                            client: client.clone(),
                            uri: uri.clone(),
                            app,
                            app_hover,
                            prelude: "".into(),
                        });
                        let input = editor.read(cx).editor().clone();
                        input.update(cx, |ed, _| {
                            let lsp = ed.lsp_mut();
                            lsp.completion_provider = Some(provider.clone());
                            lsp.hover_provider = Some(provider.clone());
                            lsp.definition_provider = Some(provider);
                        });
                    }
                    w.show_problems(cx);
                    true
                });
                // The server's problems as they come (one listener per server)
                let Some(published) = shown.unwrap_or(false).then(|| client.take_published()).flatten() else { return };
                // The wait on the server is a thread of its own: blocking in an executor task
                // holds one of its threads (in tests, the test's own thread) until the server speaks
                let (tell, told) = async_channel::unbounded::<()>();
                let waits = std::thread::Builder::new().name(format!("{name}-problems")).spawn(move || {
                    while published.recv().is_ok() {
                        // Unbounded: never full, so only a closed channel fails (and wasm has no send_blocking)
                        if tell.try_send(()).is_err() {
                            break;
                        }
                    }
                });
                if waits.is_err() {
                    return;
                }
                while told.recv().await.is_ok() {
                    if this.update(cx, |w, cx| w.show_problems(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// The open script's problems in the editor: its header's, the last save's ruff and ty, and
    /// what the language servers published.
    pub(super) fn show_problems(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.selected().cloned() else { return };
        let uri = crate::lsp::uri(&s.path);
        let mut all = s.meta.problems.clone();
        all.extend(self.tool_problems.iter().cloned());
        for c in &self.attached {
            all.extend(c.problems(&uri));
        }
        all.sort_by_key(|(line, _)| *line);
        if let Some(editor) = self.editor() {
            // ty on save and ty's server often report the same problem: one row each
            all.sort();
            all.dedup();
            editor.update(cx, |e, cx| e.set_errors(all, cx));
        }
        cx.notify();
    }
}
