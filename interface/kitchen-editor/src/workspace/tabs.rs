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
        let text = self.store.read(&s.path).unwrap_or_default();
        let language = s.language;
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
        self.rescan(cx);
        true
    }
}
