//! The open scripts: reading the folder, opening one in the editor, new scripts (a new one left
//! as its template is not kept).

use super::*;

impl CodeWorkspace {
    /// Reads the folder again.
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected().map(|s| s.path.clone());
        let mut scripts: Vec<Script> = self
            .store
            .list(&self.dir)
            .iter()
            .filter_map(|p| Script::read(p, self.store.as_ref(), self.ops.as_ref()))
            .collect();
        self.git = if self.store.is_files() { git_marks(&self.dir) } else { Default::default() };
        self.folders = self.store.folders(&self.dir);
        scripts.sort_by(|a, b| a.path.cmp(&b.path));
        self.selected = selected.and_then(|p| scripts.iter().position(|s| s.path == p));
        self.scripts = scripts;
        cx.emit(CodeEvent::ScriptsChanged);
        cx.notify();
    }

    /// Opens the script at `path` (read again first, so a new one is found); `false` when it is
    /// not one of the workspace's.
    pub fn open_path(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.rescan(cx);
        match self.scripts.iter().position(|s| s.path == path) {
            Some(i) => {
                self.select(i, window, cx);
                true
            }
            None => false,
        }
    }

    /// Opens script `i` in the editor.
    pub fn select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.scripts.get(i).cloned() else { return };
        // A new script left as its template is not kept; the list then moves
        let i = if self.drop_untouched(&s.path, cx) {
            match self.scripts.iter().position(|x| x.path == s.path) {
                Some(j) => j,
                None => return,
            }
        } else {
            i
        };
        // Back from a document to the script that stayed open, its edits kept
        if self.document.take().is_some() && self.selected == Some(i) && self.editor.is_some() {
            cx.notify();
            return;
        }
        // The editor leaving keeps its edits (its tab stays open)
        if let (Some(old), Some((view, sub))) = (self.selected().map(|s| s.path.clone()), self.editor.take())
            && old != s.path
            && self.open.contains(&old)
        {
            self.buffers.insert(old, (view, sub, self.dirty));
        }
        self.open_tab(&s.path, window, cx);
        let language = s.language;
        // An open tab's editor comes back as it was left
        if let Some((editor, sub, dirty)) = self.buffers.remove(&s.path) {
            let text = editor.read(cx).text(cx);
            self.cell_runs = Some(Self::watch_cells(&editor, cx));
            let state = editor.read(cx).editor().clone();
            self.caret_watch = Some(cx.observe(&state, |_, _, cx| cx.notify()));
            self.attach_servers(&s, &text, &editor, cx);
            self.tracking =
                Some(ChangeTracking::open(&s.path, &self.store.read(&s.path).unwrap_or_default(), self.change_base));
            self.watched = Some(Watched::new(&s.path, &text));
            self.conflict = None;
            self.editor = Some((editor, sub));
            self.selected = Some(i);
            self.refresh_cells(cx);
            self.dirty = dirty;
            self.output = None;
            self.refresh_changes(cx);
            cx.notify();
            return;
        }
        let text = self.store.read(&s.path).unwrap_or_default();
        let problems = s.meta.problems.clone();
        let editor = cx.new(|cx| {
            CodeView::new(language, text.clone(), window, cx)
                .editable(true)
                .borderless()
                .without_error_list()
                .errors(problems)
        });
        let sub = cx.subscribe(&editor, |this, _, e: &CodeChanged, cx| {
            if this.shown_formatted.as_deref() == Some(e.0.as_str()) {
                this.shown_formatted = None;
                return;
            }
            this.dirty = true;
            // An edited preview tab stays
            if this.preview.is_some() && this.preview.as_ref() == this.selected().map(|s| &s.path) {
                this.preview = None;
            }
            // The servers see each edit (their problems come back as you type)
            if let Some(path) = this.selected().map(|s| s.path.clone()) {
                let uri = crate::lsp::uri(&path);
                for c in this.attached.clone() {
                    let (uri, text) = (uri.clone(), e.0.clone());
                    cx.background_spawn(async move {
                        let _ = c.sync(&uri, &text);
                    })
                    .detach();
                }
            }
            this.refresh_changes(cx);
            this.refresh_cells(cx);
            cx.notify();
        });
        self.cell_runs = Some(Self::watch_cells(&editor, cx));
        // The caret's moves redraw the workspace (the status bar shows its place)
        let state = editor.read(cx).editor().clone();
        self.caret_watch = Some(cx.observe(&state, |_, _, cx| cx.notify()));
        complete::attach(&editor, self.words_for(language), cx);
        self.attach_servers(&s, &text, &editor, cx);
        self.tracking = Some(ChangeTracking::open(&s.path, &text, self.change_base));
        self.watched = Some(Watched::new(&s.path, &text));
        self.conflict = None;
        self.editor = Some((editor, sub));
        // Selected first: the cells take the new script's language (they took the last one's)
        self.selected = Some(i);
        self.refresh_cells(cx);
        self.dirty = false;
        self.output = None;
        self.message = None;
        self.refresh_changes(cx);
        cx.notify();
    }

    /// A new script in `language`, from a template, opened.
    pub fn new_script(
        &mut self,
        language: CodeLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let ext = if language == CodeLanguage::Rust { "rs" } else { "py" };
        let path = (1..1000)
            .map(|n| self.dir.join(format!("script_{n}.{ext}")))
            .find(|p| !self.store.exists(p))
            .ok_or("too many scripts")?;
        self.new_script_at(path, language, window, cx)
    }

    /// A new script at `path` (its folder made), from `language`'s template, opened.
    pub fn new_script_at(
        &mut self,
        path: PathBuf,
        language: CodeLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        if self.store.exists(&path) {
            return Err(format!("{} is there already", path.display()));
        }
        if let Some(dir) = path.parent() {
            self.store.create_dir(dir);
        }
        let text = match language {
            CodeLanguage::Rust => {
                "// kitchen: command = My command\n// kitchen: hint = What it does\n\nuse std::io::Read;\n\nfn main() {\n    let mut input = String::new();\n    std::io::stdin().read_to_string(&mut input).unwrap();\n    println!(\"{{\\\"ok\\\": true}}\");\n}\n"
            }
            _ => {
                "# kitchen: command = My command\n# kitchen: hint = What it does\nimport json, sys\n\ninput = json.load(sys.stdin)\ncontext = input[\"context\"]\nprint(json.dumps({\"ok\": True}))\n"
            }
        };
        self.store.write(&path, text)?;
        self.rescan(cx);
        if let Some(i) = self.scripts.iter().position(|s| s.path == path) {
            self.select(i, window, cx);
        }
        self.untouched = Some((path.clone(), text.to_string()));
        Ok(path)
    }

    /// Removes the new script still left as its template, when `next` is another one; whether it
    /// did.
    pub(super) fn drop_untouched(&mut self, next: &Path, cx: &mut Context<Self>) -> bool {
        let Some((path, template)) = self.untouched.take() else { return false };
        if path == next {
            self.untouched = Some((path, template));
            return false;
        }
        let shown =
            self.editor().filter(|_| self.selected().is_some_and(|s| s.path == path)).map(|e| e.read(cx).text(cx));
        let text = shown.or_else(|| self.store.read(&path));
        if text.as_deref() != Some(template.as_str()) || self.store.remove(&path).is_err() {
            return false;
        }
        self.selected = None;
        self.editor = None;
        self.dirty = false;
        self.forget_tab(&path, cx);
        self.rescan(cx);
        true
    }

    /// `path` as a tab: the one it has, else the preview tab turned to it (when not edited),
    /// else a new preview tab.
    fn open_tab(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.iter().any(|p| p == path) {
            self.show_tab(path, window, cx);
            return;
        }
        let reuse = self
            .preview
            .clone()
            .filter(|p| !self.buffers.get(p).is_some_and(|b| b.2))
            .filter(|p| !(self.dirty && self.selected().is_some_and(|s| &s.path == p)));
        match reuse.and_then(|p| self.open.iter().position(|o| *o == p)) {
            Some(ix) => {
                let old = std::mem::replace(&mut self.open[ix], path.to_path_buf());
                self.buffers.remove(&old);
                self.retarget_tab(&old, path, cx);
            }
            None => {
                self.open.push(path.to_path_buf());
                self.add_tab(path, window, cx);
            }
        }
        self.preview = Some(path.to_path_buf());
        self.show_tab(path, window, cx);
    }

    /// Keeps tab `path` open when it is the preview (a double-click, an edit).
    pub(super) fn pin_tab(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.preview.as_deref() == Some(path) {
            self.preview = None;
            cx.notify();
        }
    }

    /// A tab closed: its editor goes, and another open tab shows when it was the selected one.
    pub(super) fn close_tab(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.selected().is_some_and(|s| s.path == path);
        self.forget_tab(path, cx);
        if was {
            self.editor = None;
            self.selected = None;
            self.dirty = false;
            self.cells.clear();
            if let Some(next) = self.open.last().cloned()
                && let Some(i) = self.scripts.iter().position(|s| s.path == next)
            {
                self.select(i, window, cx);
            }
        }
        cx.notify();
    }

    fn forget_tab(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.open.retain(|p| p != path);
        self.buffers.remove(path);
        if self.preview.as_deref() == Some(path) {
            self.preview = None;
        }
        self.drop_tab_panel(path, cx);
    }

    /// Tab `path` differs from its file.
    pub(super) fn tab_dirty(&self, path: &Path) -> bool {
        if self.selected().is_some_and(|s| s.path == path) {
            return self.dirty;
        }
        self.buffers.get(path).is_some_and(|b| b.2)
    }

    /// Tab `path` is the preview.
    pub(super) fn tab_preview(&self, path: &Path) -> bool {
        self.preview.as_deref() == Some(path)
    }

    /// The editor of a tab not selected now (its split shows it).
    pub(super) fn tab_view(&self, path: &Path) -> Option<Entity<CodeView>> {
        self.buffers.get(path).map(|b| b.0.clone())
    }

    /// Selects the script at `path` (a tab's click).
    pub(super) fn select_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected().is_some_and(|s| s.path == path) {
            return;
        }
        if let Some(i) = self.scripts.iter().position(|s| s.path == path) {
            self.select(i, window, cx);
        }
    }
}
