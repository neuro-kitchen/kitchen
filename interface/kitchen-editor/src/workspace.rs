//! The Code workspace: one space to write the app's custom commands and pipeline steps, in
//! Python or Rust. Scripts tree on the left, the editor (kitchen-ui's `CodeView`: highlighting,
//! errors on their lines) in the middle, the run panel (output, the result, errors) under it.
//!
//! A script runs against what is in front of the user ([`crate::run`]); its header says what it is
//! ([`crate::header`]). With `command`, the script becomes a command ([`CodeWorkspace::register`]);
//! with `node`, a pipeline step ([`CodeWorkspace::nodes`]) whose port types are the app's
//! ([`CodeWorkspace::new`] takes them). Running a script is a job with a cancel button; what it
//! ran is reported ([`CodeEvent::Finished`]) for the app to record in its session.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, px,
};
use kitchen_shell::command::{CommandSpec, Registry};
use kitchen_shell::jobs;
use kitchen_ui::theme::{self, color};
use kitchen_ui::widgets::{CodeChanged, CodeLanguage, CodeView, EmptyState};
use serde_json::{Value, json};

use crate::changes::{ChangeBase, ChangeTracking, summary_text};
use crate::complete::{self, Vocabulary};
use crate::external::{self, ExternalEditor, FileChange, Watched};
use crate::header::Port;
use crate::keys::{self, OpenExternal, RunScript, SaveScript, ToggleChanges, with_key};
use crate::run::{AsyncRunner, RunOutput, Runner, default_runner};
use crate::script::Script;
use crate::store::{FileStore, ScriptStore};

/// A script as a pipeline node: typed ports, run by its script.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSpec {
    /// Its id (`script.<name>`).
    pub id: String,
    /// Its title (the command title, else the file name).
    pub title: String,
    /// Its inputs.
    pub inputs: Vec<Port>,
    /// Its outputs.
    pub outputs: Vec<Port>,
    /// The script that runs it.
    pub script: PathBuf,
}

/// What the workspace tells its owner.
#[derive(Clone, Debug, PartialEq)]
pub enum CodeEvent {
    /// A script ran (record it in the session).
    Finished {
        /// The script.
        script: PathBuf,
        /// Its input.
        input: Value,
        /// What it produced.
        output: RunOutput,
    },
    /// Scripts were added, saved or removed: commands and nodes may have changed.
    ScriptsChanged,
    /// "Add to pipeline" on a node script: the app adds the step to its open pipeline.
    AddToPipeline(NodeSpec),
}

/// Gives the script the context: what is shown now.
pub type ContextFn = Rc<dyn Fn(&App) -> Value>;

/// The Code workspace.
pub struct CodeWorkspace {
    dir: PathBuf,
    /// Where the scripts are kept (files; memory in the browser).
    store: Rc<dyn ScriptStore>,
    /// How decorated operations read (`@dspk.op`): such a script is a pipeline node too.
    ops: Option<kitchen_scripts::Options>,
    port_types: Vec<String>,
    runner: Runner,
    /// Runs instead of `runner` when set (a page whose scripts run on its server).
    async_runner: Option<AsyncRunner>,
    context: ContextFn,
    scripts: Vec<Script>,
    selected: Option<usize>,
    editor: Option<(Entity<CodeView>, Subscription)>,
    /// The editor's text differs from the file.
    dirty: bool,
    /// Change marks shown in the gutter (the toggle), against what.
    show_changes: bool,
    change_base: ChangeBase,
    /// The open script's baselines.
    tracking: Option<ChangeTracking>,
    /// `+3 ~1 −2` for the toolbar, while the marks show.
    changes_text: Option<String>,
    running: Option<u64>,
    output: Option<RunOutput>,
    message: Option<(bool, String)>,
    registered: Vec<String>,
    /// The app's setting for the external editor (a command line), if any.
    external_setting: Option<String>,
    /// The open script, watched for writes from outside.
    watched: Option<Watched>,
    /// Written outside while edited here: the outside text, until the user picks one.
    conflict: Option<String>,
    /// The text ruff formatted on save, shown in the editor at the next frame (it needs the window).
    formatted: Option<String>,
    /// That text once shown: its change event is not an edit.
    shown_formatted: Option<String>,
    /// ruff's and ty's problems from the last save (`python_check`).
    tool_problems: Vec<(usize, String)>,
    /// The language servers of this process (ty's, ruff's), one per folder.
    servers: Arc<Mutex<crate::lsp::Servers>>,
    /// The servers the open script is shown to.
    attached: Vec<Arc<crate::lsp::LspClient>>,
    _watch: Option<Task<()>>,
    /// What the editor completes: the app's names and Python's.
    vocabulary: Rc<Vocabulary>,
    /// The output drawer under the editor shows.
    console_open: bool,
    /// The scripts list shows.
    sidebar_open: bool,
    /// The scripts list is left of the editor (else right).
    files_left: bool,
    /// The scripts list's width.
    files_w: f32,
    /// Resizing the scripts list: where the drag started, and the width then.
    files_drag: Option<(f32, f32)>,
    /// Folders folded in the scripts list.
    folded: std::collections::BTreeSet<PathBuf>,
    /// The Console under the editor, when the app has one; whether it shows.
    repl: Option<Entity<crate::console::ConsoleView>>,
    repl_open: bool,
    /// Each script's state in git (modified, new), read on every rescan.
    git: std::collections::HashMap<PathBuf, GitMark>,
}

/// A file's state against the last commit, as the scripts tree colours it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitMark {
    /// Changed since the last commit.
    Modified,
    /// Not in git yet, or added.
    New,
}

/// How often the open script is looked at for writes from outside.
const WATCH_EVERY: Duration = Duration::from_millis(700);

impl EventEmitter<CodeEvent> for CodeWorkspace {}

impl CodeWorkspace {
    /// The scripts in `dir` (created when missing); `port_types` are the types a node may use,
    /// `context` what a script sees as shown.
    pub fn new(
        dir: impl Into<PathBuf>,
        port_types: Vec<String>,
        context: impl Fn(&App) -> Value + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_store(dir, Rc::new(FileStore), None, port_types, context, window, cx)
    }

    /// The scripts in `dir` of `store` (the browser's: [`MemoryStore`](crate::MemoryStore)); with
    /// `ops`, decorated operations (`@dspk.op`) are pipeline nodes without a `node` header line.
    pub fn with_store(
        dir: impl Into<PathBuf>,
        store: Rc<dyn ScriptStore>,
        ops: Option<kitchen_scripts::Options>,
        port_types: Vec<String>,
        context: impl Fn(&App) -> Value + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dir = dir.into();
        store.create_dir(&dir);
        let watch = store.is_files();
        let mut ws = Self {
            dir,
            store,
            ops,
            port_types,
            runner: default_runner(),
            async_runner: None,
            context: Rc::new(context),
            scripts: Vec::new(),
            selected: None,
            editor: None,
            dirty: false,
            show_changes: false,
            change_base: ChangeBase::default(),
            tracking: None,
            changes_text: None,
            running: None,
            output: None,
            message: None,
            registered: Vec::new(),
            external_setting: None,
            watched: None,
            conflict: None,
            formatted: None,
            shown_formatted: None,
            tool_problems: Vec::new(),
            servers: Arc::default(),
            attached: Vec::new(),
            _watch: None,
            vocabulary: Rc::new(Vocabulary::python()),
            console_open: true,
            sidebar_open: true,
            files_left: true,
            files_w: 248.,
            files_drag: None,
            folded: Default::default(),
            repl: None,
            repl_open: false,
            git: Default::default(),
        };
        ws._watch = watch.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(WATCH_EVERY).await;
                    if this.update_in(cx, |w, window, cx| w.check_outside(window, cx)).is_err() {
                        break;
                    }
                }
            })
        });
        ws.rescan(cx);
        if !ws.scripts.is_empty() {
            ws.select(0, window, cx);
        }
        ws
    }

    /// Shows `console` under the editor (its button is in the tab bar).
    pub fn set_console(&mut self, console: Entity<crate::console::ConsoleView>) {
        self.repl = Some(console);
        self.repl_open = true;
    }

    /// Runs scripts with `runner` instead of the default.
    pub fn set_runner(&mut self, runner: Runner) {
        self.runner = runner;
    }

    /// Runs scripts with `runner`, awaited on the UI thread (a page's link to its server), instead
    /// of a runner off it.
    pub fn set_async_runner(&mut self, runner: AsyncRunner) {
        self.async_runner = Some(runner);
    }

    /// The scripts found.
    pub fn scripts(&self) -> &[Script] {
        &self.scripts
    }

    /// The selected script.
    pub fn selected(&self) -> Option<&Script> {
        self.selected.and_then(|i| self.scripts.get(i))
    }

    /// The last run's output.
    pub fn output(&self) -> Option<&RunOutput> {
        self.output.as_ref()
    }

    /// Whether a script runs now.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The editor, when a script is open.
    pub fn editor(&self) -> Option<Entity<CodeView>> {
        self.editor.as_ref().map(|(e, _)| e.clone())
    }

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
        let text = self.store.read(&s.path).unwrap_or_default();
        let language = s.language;
        let problems = s.meta.problems.clone();
        let editor = cx.new(|cx| CodeView::new(language, text.clone(), window, cx).editable(true).errors(problems));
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
            cx.notify();
        });
        complete::attach(&editor, self.vocabulary.clone(), cx);
        self.attach_servers(&s, &text, &editor, cx);
        self.tracking = Some(ChangeTracking::open(&s.path, &text, self.change_base));
        self.watched = Some(Watched::new(&s.path, &text));
        self.conflict = None;
        self.editor = Some((editor, sub));
        self.selected = Some(i);
        self.dirty = false;
        self.output = None;
        self.message = None;
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Shows a Python script to ty's and ruff's language servers when Settings › Python tools has
    /// them on (desktop): started off the UI thread for the script's folder, then ty's answers
    /// join the editor's completions, hover and definitions, and both servers' problems its marks.
    fn attach_servers(&mut self, s: &Script, text: &str, editor: &Entity<CodeView>, cx: &mut Context<Self>) {
        self.attached.clear();
        if cfg!(target_family = "wasm") || s.language != CodeLanguage::Python {
            return;
        }
        use kitchen_services::python_tools::{self, PyTool};
        let tools = python_tools::current();
        let mut wanted = Vec::new();
        if tools.ty_server
            && let Some(p) = python_tools::find(PyTool::Ty)
        {
            wanted.push(("ty", p));
        }
        if tools.ruff_server
            && let Some(p) = python_tools::find(PyTool::Ruff)
        {
            wanted.push(("ruff", p));
        }
        let Some(root) = s.path.parent().map(Path::to_path_buf) else { return };
        for (name, program) in wanted {
            let (servers, root, path, text) = (self.servers.clone(), root.clone(), s.path.clone(), text.to_string());
            let (editor, vocabulary) = (editor.downgrade(), self.vocabulary.clone());
            cx.spawn(async move |this, cx| {
                let uri = crate::lsp::uri(&path);
                let u = uri.clone();
                let started = cx
                    .background_spawn(async move {
                        let c = servers.lock().ok()?.get(name, &program, &root)?;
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
                    if name == "ty"
                        && let Some(editor) = editor.upgrade()
                    {
                        let (app, app_hover) = complete::app_providers(vocabulary.clone());
                        let provider = Rc::new(crate::lsp::ServerProvider {
                            client: client.clone(),
                            uri: uri.clone(),
                            app,
                            app_hover,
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
                let published = Arc::new(Mutex::new(published));
                loop {
                    let p = published.clone();
                    let got = cx.background_spawn(async move { p.lock().ok()?.recv().ok() }).await;
                    if got.is_none() || this.update(cx, |w, cx| w.show_problems(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// The open script's problems in the editor: its header's, the last save's ruff and ty, and
    /// what the language servers published.
    fn show_problems(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.selected().cloned() else { return };
        let uri = crate::lsp::uri(&s.path);
        let mut all = s.meta.problems.clone();
        all.extend(self.tool_problems.iter().cloned());
        for c in &self.attached {
            all.extend(c.problems(&uri));
        }
        all.sort_by_key(|(line, _)| *line);
        if let Some(editor) = self.editor() {
            editor.update(cx, |e, cx| e.set_errors(all, cx));
        }
        cx.notify();
    }

    /// Completes `vocabulary`'s names (the app's API and the libraries its scripts use) besides
    /// Python's and the script's own; scripts opened from now on get it.
    pub fn set_vocabulary(&mut self, vocabulary: Vocabulary) {
        self.vocabulary = Rc::new(Vocabulary::python().with(vocabulary));
    }

    /// Uses `command` (`code -g {file}:{line}`) as the external editor; none: the environment's
    /// or a known one (`external::resolve`). The app's Settings set it.
    pub fn set_external_editor(&mut self, command: Option<String>) {
        self.external_setting = command.filter(|c| !c.trim().is_empty());
    }

    /// The editor "Open in editor" starts.
    pub fn external_editor(&self) -> ExternalEditor {
        external::resolve(self.external_setting.as_deref())
    }

    /// Opens the script in the external editor, saved first so it sees what is shown here; the
    /// workspace follows the file while it is edited there.
    pub fn open_external(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.store.is_files() {
            return Err("Scripts here are not files: no external editor".into());
        }
        if self.dirty {
            self.save(cx)?;
        }
        let path = self.selected().map(|s| s.path.clone()).ok_or("no script open")?;
        let line = self.editor().and_then(|e| e.read(cx).error_list().first().map(|(l, _)| *l)).unwrap_or(1);
        let editor = self.external_editor();
        editor.open(&path, line)?;
        self.message = Some((false, format!("Opened in {}: changes there show here when saved", editor.name)));
        cx.notify();
        Ok(())
    }

    /// Written outside while edited here: the outside text.
    pub fn conflict(&self) -> Option<&str> {
        self.conflict.as_deref()
    }

    /// Settles a conflict: `theirs` takes the file's text, else the text here stays (and the
    /// next save writes it over the file).
    pub fn resolve_conflict(&mut self, theirs: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.conflict.take() else { return };
        if theirs {
            self.take_outside(text, window, cx);
        }
        cx.notify();
    }

    /// Looks at the open script for writes from outside: taken when nothing was edited here,
    /// else held as a conflict for the user to settle.
    fn check_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(watched) = &mut self.watched else { return };
        match watched.check() {
            FileChange::Same => {}
            FileChange::Gone => {
                self.message = Some((true, format!("{} was deleted or moved outside", watched.path().display())));
                self.watched = None;
                self.rescan(cx);
            }
            FileChange::Changed(text) if self.dirty => {
                self.conflict = Some(text);
                cx.notify();
            }
            FileChange::Changed(text) => {
                self.take_outside(text, window, cx);
                self.message = Some((false, "Reloaded: changed in another editor".into()));
            }
        }
    }

    /// Shows `text`, read from the file, as the script's text (not edited here).
    fn take_outside(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let path = self.selected().map(|s| s.path.clone());
        editor.update(cx, |e, cx| e.set_text(text.clone(), window, cx));
        self.dirty = false;
        if let Some(path) = path {
            if let Some(t) = &mut self.tracking {
                t.reloaded(&path, &text);
            }
            if let Some(w) = &mut self.watched {
                w.wrote(&text);
            }
        }
        self.rescan(cx);
        let problems = self.selected().map(|s| s.meta.problems.clone()).unwrap_or_default();
        editor.update(cx, |e, cx| e.set_errors(problems, cx));
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Whether the change marks show.
    pub fn changes_shown(&self) -> bool {
        self.show_changes
    }

    /// What the change marks compare against.
    pub fn change_base(&self) -> ChangeBase {
        self.change_base
    }

    /// The open script's baselines.
    pub fn change_tracking(&self) -> Option<&ChangeTracking> {
        self.tracking.as_ref()
    }

    /// Shows or hides the change marks (the toolbar button and the `[code] toggle_changes` key).
    pub fn toggle_changes(&mut self, cx: &mut Context<Self>) {
        self.show_changes = !self.show_changes;
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Compares the marks against `base` (shown at once); an error when it is the last commit and
    /// the script is not in a repository with one.
    pub fn set_change_base(&mut self, base: ChangeBase, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(t) = &mut self.tracking
            && !t.set_base(base)
        {
            return Err("This script is not in a git repository with a commit".into());
        }
        self.change_base = base;
        self.show_changes = true;
        self.refresh_changes(cx);
        cx.notify();
        Ok(())
    }

    /// Hands the marks to the editor (none while hidden).
    fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let Some((editor, _)) = &self.editor else { return };
        let editor = editor.clone();
        let marks = match (&self.tracking, self.show_changes) {
            (Some(t), true) => t.marks(&editor.read(cx).text(cx)),
            _ => Vec::new(),
        };
        self.changes_text = self.show_changes.then(|| summary_text(&marks));
        editor.update(cx, |e, cx| e.set_changes(marks, cx));
    }

    /// Writes the editor's text to the selected script, and reads its header again.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let (Some(i), Some(editor)) = (self.selected, self.editor()) else { return Err("no script open".into()) };
        let mut text = editor.read(cx).text(cx);
        let path = self.scripts[i].path.clone();
        let python = cfg!(not(target_family = "wasm")) && self.scripts[i].language == CodeLanguage::Python;
        // ruff formats a Python script as it is saved (Settings › Python tools)
        if python
            && let Some(f) = crate::python_check::format(&path, &text)
            && f != text
        {
            text = f.clone();
            self.formatted = Some(f);
        }
        self.store.write(&path, &text)?;
        self.dirty = false;
        self.conflict = None;
        if let Some(w) = &mut self.watched {
            w.wrote(&text);
        }
        if let Some(t) = &mut self.tracking {
            t.saved(&path, &text);
        }
        self.refresh_changes(cx);
        self.rescan(cx);
        self.tool_problems.clear();
        let problems = self.selected().map(|s| s.meta.problems.clone()).unwrap_or_default();
        editor.update(cx, |e, cx| e.set_errors(problems, cx));
        self.message = Some((false, format!("Saved {}", path.display())));
        let uri = crate::lsp::uri(&path);
        for c in &self.attached {
            let _ = c.sync(&uri, &text).and_then(|_| c.saved(&uri));
        }
        // ruff's lint and ty's types, off the UI thread, then beside the header's problems
        if python {
            let (p, t) = (path.clone(), text.clone());
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async move { crate::python_check::problems(&p, &t) }).await;
                let _ = this.update(cx, |w, cx| {
                    if w.selected().map(|s| &s.path) != Some(&path) {
                        return;
                    }
                    w.tool_problems = found;
                    w.show_problems(cx);
                });
            })
            .detach();
        }
        Ok(())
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
        Ok(path)
    }

    /// Runs the selected script (saved first) with `args`, off the UI thread, as a job.
    pub fn run_selected(&mut self, args: Value, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty {
            self.save(cx)?;
        }
        let script = self.selected().cloned().ok_or("no script open")?;
        self.run(script, args, cx)
    }

    /// Runs `script` with `args`, off the UI thread, as a job; the output shows in the run panel.
    pub fn run(&mut self, script: Script, args: Value, cx: &mut Context<Self>) -> Result<(), String> {
        if self.running.is_some() {
            return Err("a script is running".into());
        }
        let job = jobs::start("script", &format!("Running {}", script.name()), false)?;
        self.running = Some(job.id);
        self.message = None;
        let input = json!({ "args": args, "context": (self.context)(cx) });
        let runner = self.runner.clone();
        let pending = self
            .async_runner
            .as_ref()
            .map(|r| r(&script, self.store.read(&script.path).unwrap_or_default(), input.clone()));
        let (s2, i2) = (script.clone(), input.clone());
        cx.spawn(async move |this, cx| {
            let out = match pending {
                Some(run) => run.await,
                None => cx.background_executor().spawn(async move { runner(&s2, &i2) }).await,
            };
            let cancelled = job.cancelled();
            drop(job);
            let _ = this.update(cx, |w, cx| {
                w.running = None;
                match out {
                    _ if cancelled => w.message = Some((true, "Stopped".into())),
                    Ok(output) => {
                        if let Some((editor, _)) = &w.editor
                            && w.selected().is_some_and(|s| s.path == script.path)
                        {
                            let errors = output.errors.clone();
                            editor.clone().update(cx, |e, cx| e.set_errors(errors, cx));
                        }
                        cx.emit(CodeEvent::Finished { script: script.path.clone(), input, output: output.clone() });
                        w.output = Some(output);
                    }
                    Err(e) => w.message = Some((true, e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }

    /// The open script as a pipeline step, when it is one with port types this app has (else why
    /// not).
    pub fn selected_node(&self) -> Result<NodeSpec, String> {
        let s = self.selected().ok_or("no script open")?;
        let (nodes, bad) = self.nodes();
        nodes.into_iter().find(|n| n.script == s.path).ok_or_else(|| {
            bad.into_iter()
                .find(|b| b.starts_with(&format!("{}:", s.name())))
                .unwrap_or_else(|| "Not a pipeline step: add `kitchen: node = in …; out …` to its header".into())
        })
    }

    /// Asks the app to add the open script to its pipeline ([`CodeEvent::AddToPipeline`]), saved
    /// first so the step runs what is shown.
    pub fn add_to_pipeline(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty {
            self.save(cx)?;
        }
        let node = self.selected_node()?;
        self.message = Some((false, format!("Added {} to the pipeline", node.title)));
        cx.emit(CodeEvent::AddToPipeline(node));
        cx.notify();
        Ok(())
    }

    /// The scripts that are pipeline nodes, checked against the app's port types (a node naming
    /// another type is left out, with the reason in the second list).
    pub fn nodes(&self) -> (Vec<NodeSpec>, Vec<String>) {
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        for s in &self.scripts {
            let Some((inputs, outputs)) = &s.meta.node else { continue };
            let unknown: Vec<&str> = inputs
                .iter()
                .chain(outputs)
                .map(|p| p.ty.as_str())
                .filter(|t| !self.port_types.iter().any(|k| k == t))
                .collect();
            if unknown.is_empty() {
                ok.push(NodeSpec {
                    id: format!("script.{}", s.name()),
                    title: s.meta.command.clone().unwrap_or_else(|| s.name()),
                    inputs: inputs.clone(),
                    outputs: outputs.clone(),
                    script: s.path.clone(),
                });
            } else {
                bad.push(format!(
                    "{}: unknown port type {} (this app has {})",
                    s.name(),
                    unknown.join(", "),
                    self.port_types.join(", ")
                ));
            }
        }
        (ok, bad)
    }

    /// Registers each command script in `registry` (its arguments the schema its header gives;
    /// running it starts it as a job and answers at once), replacing the ones registered before.
    pub fn register(&mut self, registry: &Registry, me: WeakEntity<Self>) {
        for id in self.registered.drain(..) {
            registry.remove(&id);
        }
        for s in &self.scripts {
            let (Some(id), Some(title)) = (s.command_id(), s.meta.command.clone()) else { continue };
            let (me1, script) = (me.clone(), s.clone());
            let mut c = CommandSpec::raw(
                id.clone(),
                title,
                if s.language == CodeLanguage::Rust { IconName::FileCode } else { IconName::FileText },
                s.meta.args.clone(),
                Rc::new(move |args, _, cx| {
                    let started = id_of(&script);
                    let script = script.clone();
                    me1.update(cx, |w, cx| w.run(script, args, cx)).map_err(|e| e.to_string())??;
                    Ok(json!({ "started": started }))
                }),
            )
            .group("Scripts")
            .hint(s.meta.hint.clone().unwrap_or_else(|| format!("Runs {}", s.path.display())));
            let me2 = me.clone();
            c = c.enabled(move |cx| match me2.upgrade().map(|w| w.read(cx).is_running()) {
                Some(false) => Ok(()),
                Some(true) => Err("A script is running".into()),
                None => Err("The Code workspace is closed".into()),
            });
            registry.add(c);
            self.registered.push(id);
        }
    }
}

fn id_of(s: &Script) -> String {
    s.command_id().unwrap_or_else(|| s.name())
}

impl Render for CodeWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(text) = self.formatted.take()
            && let Some(editor) = self.editor()
        {
            self.shown_formatted = Some(text.clone());
            editor.update(cx, |e, cx| e.set_text(text, window, cx));
        }
        let running = self.running.is_some();
        let selected = self.selected().cloned();
        let what = selected.as_ref().map(|s| match (&s.meta.command, &s.meta.node) {
            (Some(c), Some((i, o))) => format!("Command \"{c}\" · node {} → {}", ports(i), ports(o)),
            (Some(c), None) => format!("Command \"{c}\""),
            (None, Some((i, o))) => format!("Node {} → {}", ports(i), ports(o)),
            (None, None) => "A plain script (add `kitchen: command = …` or `node = …` to its header)".into(),
        });
        let is_node = selected.as_ref().is_some_and(|s| s.meta.node.is_some());

        // The tab bar: the open script, then what the workspace does
        let tab = selected.as_ref().map(|s| {
            h_flex()
                .flex_none()
                .min_w_0()
                .max_w(px(260.))
                .px(px(theme::SM))
                .h(px(24.))
                .gap(px(6.))
                .items_center()
                .rounded(px(theme::RADIUS))
                .bg(color::control())
                .child(
                    Icon::new(if s.language == CodeLanguage::Rust { IconName::FileCode } else { IconName::FileText })
                        .xsmall()
                        .text_color(color::accent_mark()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text())
                        .child(format!("{}{}", s.name(), if self.dirty { " •" } else { "" })),
                )
        });
        let tab_bar = h_flex()
            .flex_none()
            .h(px(34.))
            .px(px(theme::SM))
            .gap(px(theme::XS))
            .items_center()
            .border_b_1()
            .border_color(color::border())
            .bg(color::panel())
            .children(tab)
            .child(div().flex_1().min_w_0())
            .when(selected.is_some(), |d| d.child(self.changes_controls(cx)))
            .child(
                Button::new("code-new-py")
                    .ghost()
                    .xsmall()
                    .icon(IconName::FilePlus)
                    .label("New .py")
                    .tooltip("A new Python script")
                    .on_click(cx.listener(|w, _, window, cx| {
                        if let Err(e) = w.new_script(CodeLanguage::Python, window, cx) {
                            w.message = Some((true, e));
                        }
                    })),
            )
            .child(
                Button::new("code-new-rs")
                    .ghost()
                    .xsmall()
                    .icon(IconName::FilePlus)
                    .label("New .rs")
                    .tooltip("A new Rust script (runs with rust-script)")
                    .on_click(cx.listener(|w, _, window, cx| {
                        if let Err(e) = w.new_script(CodeLanguage::Rust, window, cx) {
                            w.message = Some((true, e));
                        }
                    })),
            )
            .when(selected.is_some(), |d| {
                let save = Button::new("code-save")
                    .xsmall()
                    .icon(IconName::Save)
                    .label("Save")
                    .tooltip(with_key("Save", "save"))
                    .disabled(!self.dirty)
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Err(e) = w.save(cx) {
                            w.message = Some((true, e));
                        }
                    }));
                d.child(if self.dirty { save.primary() } else { save.outline() })
                    .child(
                        Button::new("code-add-to-pipeline")
                            .outline()
                            .xsmall()
                            .icon(IconName::Workflow)
                            .label("Add to Pipeline")
                            .tooltip(if is_node {
                                "Add this step to the open pipeline"
                            } else {
                                "Declare `node = …` in its header first"
                            })
                            .disabled(!is_node)
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.add_to_pipeline(cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                    .child(
                        Button::new("code-run")
                            .xsmall()
                            .primary()
                            .icon(IconName::Play)
                            .label(if running { "Running…" } else { "Run" })
                            .tooltip(with_key("Run", "run"))
                            .disabled(running)
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let Err(e) = w.run_selected(Value::Null, cx) {
                                    w.message = Some((true, e));
                                }
                            })),
                    )
                    .when(self.store.is_files(), |row| {
                        row.child(
                            Button::new("code-open-external")
                                .ghost()
                                .xsmall()
                                .icon(IconName::ExternalLink)
                                .tooltip(with_key(&format!("Open in {}", self.external_editor().name), "open_external"))
                                .on_click(cx.listener(|w, _, _, cx| {
                                    if let Err(e) = w.open_external(cx) {
                                        w.message = Some((true, e));
                                    }
                                })),
                        )
                    })
            })
            .children(self.repl.is_some().then(|| {
                Button::new("code-toggle-console")
                    .ghost()
                    .xsmall()
                    .label("Console")
                    .selected(self.repl_open)
                    .tooltip("Show or hide the Console")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.repl_open = !w.repl_open;
                        cx.notify();
                    }))
            }))
            .child(
                Button::new("code-toggle-output")
                    .ghost()
                    .xsmall()
                    .label("Output")
                    .selected(self.console_open)
                    .tooltip("Show or hide the output")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.console_open = !w.console_open;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("code-toggle-scripts")
                    .ghost()
                    .xsmall()
                    .icon(IconName::PanelRight)
                    .selected(self.sidebar_open)
                    .tooltip("Show or hide the scripts")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.sidebar_open = !w.sidebar_open;
                        cx.notify();
                    })),
            );

        let conflict = self.conflict.is_some().then(|| {
            h_flex()
                .flex_none()
                .gap(px(theme::SM))
                .px(px(theme::MD))
                .py(px(theme::SM))
                .items_center()
                .bg(color::raised())
                .border_b_1()
                .border_color(color::warning())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child("Changed in another editor while edited here. Which text do you keep?"),
                )
                .child(
                    Button::new("code-conflict-theirs")
                        .small()
                        .outline()
                        .label("Use the file's")
                        .on_click(cx.listener(|w, _, window, cx| w.resolve_conflict(true, window, cx))),
                )
                .child(
                    Button::new("code-conflict-mine")
                        .small()
                        .outline()
                        .label("Keep mine")
                        .on_click(cx.listener(|w, _, window, cx| w.resolve_conflict(false, window, cx))),
                )
        });

        // The output drawer: what the script is (its header), then its last run
        let console = self.console_open.then(|| {
            v_flex()
                .flex_none()
                .h(px(160.))
                .w_full()
                .border_t_1()
                .border_color(color::border())
                .bg(color::panel())
                .child(
                    h_flex()
                        .flex_none()
                        .h(px(28.))
                        .px(px(theme::MD))
                        .gap(px(theme::SM))
                        .items_center()
                        .border_b_1()
                        .border_color(color::border())
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color::text_muted())
                                .child("OUTPUT"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(color::accent_mark())
                                .child(what.clone().unwrap_or_default()),
                        )
                        .child(
                            Button::new("code-close-output")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Hide the output")
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.console_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .id("code-output")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(theme::MD))
                        .py(px(theme::XS))
                        .gap(px(2.))
                        .children(self.message.clone().map(|(err, m)| {
                            div().text_xs().text_color(if err { color::danger() } else { color::text_muted() }).child(m)
                        }))
                        .when(running, |d| d.child(div().text_xs().text_color(color::warning()).child("Running…")))
                        .children(self.output.clone().map(|o| {
                            v_flex()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if o.ok { color::success() } else { color::danger() })
                                        .child(if o.ok { "Finished" } else { "Failed" }),
                                )
                                .children(o.result.map(|r| {
                                    div()
                                        .text_xs()
                                        .font_family(theme::fonts::MONO)
                                        .text_color(color::text())
                                        .child(format!("Result: {r}"))
                                }))
                                .children(
                                    o.stdout
                                        .lines()
                                        .map(|l| {
                                            div()
                                                .text_xs()
                                                .font_family(theme::fonts::MONO)
                                                .text_color(color::text_muted())
                                                .child(l.to_string())
                                        })
                                        .collect::<Vec<_>>(),
                                )
                                .children(
                                    o.stderr
                                        .lines()
                                        .map(|l| {
                                            div()
                                                .text_xs()
                                                .font_family(theme::fonts::MONO)
                                                .text_color(color::danger())
                                                .child(l.to_string())
                                        })
                                        .collect::<Vec<_>>(),
                                )
                        }))
                        .when(self.message.is_none() && self.output.is_none() && !running, |d| {
                            d.child(div().text_xs().text_color(color::text_muted()).child(if selected.is_some() {
                                "Run the script to see its output here."
                            } else {
                                "Select a script on the right, or start one with New .py or New .rs."
                            }))
                        }),
                )
        });

        let body = match &self.editor {
            Some((editor, _)) => div().flex_1().min_h_0().w_full().child(editor.clone()).into_any_element(),
            None => div()
                .flex_1()
                .min_h_0()
                .child(EmptyState::new(
                    IconName::SquareTerminal,
                    "No script",
                    format!(
                        "Scripts in {} become commands and pipeline nodes. Start one with New .py or New .rs.",
                        self.dir.display()
                    ),
                ))
                .into_any_element(),
        };

        let sidebar = self.sidebar_open.then(|| self.files_pane(cx));
        let left = self.files_left;
        let (files_left, files_right) = if left { (sidebar, None) } else { (None, sidebar) };

        h_flex()
            .id("code-workspace")
            .key_context(keys::CONTEXT)
            .on_action(cx.listener(|w, _: &ToggleChanges, _, cx| w.toggle_changes(cx)))
            .on_action(cx.listener(|w, _: &SaveScript, _, cx| {
                if let Err(e) = w.save(cx) {
                    w.message = Some((true, e));
                }
            }))
            .on_action(cx.listener(|w, _: &OpenExternal, _, cx| {
                if let Err(e) = w.open_external(cx) {
                    w.message = Some((true, e));
                }
            }))
            .on_action(cx.listener(|w, _: &RunScript, _, cx| {
                if let Err(e) = w.run_selected(Value::Null, cx) {
                    w.message = Some((true, e));
                }
            }))
            .size_full()
            .p(px(theme::PANE_GAP))
            .gap(px(theme::PANE_GAP))
            .bg(color::chrome())
            .on_mouse_move(cx.listener(|w, e: &gpui_kit::MouseMoveEvent, _, cx| {
                if let Some((x0, w0)) = w.files_drag {
                    if e.pressed_button.is_none() {
                        w.files_drag = None;
                        return;
                    }
                    let dx = e.position.x.as_f32() - x0;
                    w.files_w = (if w.files_left { w0 + dx } else { w0 - dx }).clamp(180., 520.);
                    cx.notify();
                }
            }))
            .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, _| w.files_drag = None))
            .children(files_left)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(theme::RADIUS_LG))
                    .overflow_hidden()
                    .bg(color::canvas())
                    .child(tab_bar)
                    .children(conflict)
                    .child(body)
                    .children(console)
                    .children(self.repl.as_ref().filter(|_| self.repl_open).map(|c| {
                        div()
                            .flex_none()
                            .h(px(320.))
                            .w_full()
                            .border_t_1()
                            .border_color(color::border())
                            .child(c.clone())
                    })),
            )
            .children(files_right)
    }
}

/// The git state of every changed file under `dir` (none when it is not in a repository).
fn git_marks(dir: &std::path::Path) -> std::collections::HashMap<PathBuf, GitMark> {
    let mut out = std::collections::HashMap::new();
    let git = |args: &[&str]| {
        std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|o| o.status.success())
    };
    let Some(root) = git(&["rev-parse", "--show-toplevel"]) else { return out };
    let root = PathBuf::from(String::from_utf8_lossy(&root.stdout).trim());
    let Some(st) = git(&["status", "--porcelain=v1", "--untracked-files=all", "--", "."]) else { return out };
    for line in String::from_utf8_lossy(&st.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let (code, path) = line.split_at(3);
        let mark = if code.starts_with("??") || code.starts_with('A') { GitMark::New } else { GitMark::Modified };
        let path = path.rsplit(" -> ").next().unwrap_or(path).trim_matches('"');
        out.insert(root.join(path), mark);
    }
    out
}

/// A row of the scripts tree.
enum TreeRow {
    Folder { path: PathBuf, name: String, depth: usize, folded: bool },
    File { index: usize, depth: usize },
}

impl CodeWorkspace {
    /// The scripts folder as rows: folders first, then files, each folder's rows under it unless
    /// it is folded.
    fn tree_rows(&self) -> Vec<TreeRow> {
        use std::collections::BTreeMap;
        #[derive(Default)]
        struct Dir {
            dirs: BTreeMap<String, Dir>,
            files: Vec<usize>,
        }
        let mut root = Dir::default();
        for (i, s) in self.scripts.iter().enumerate() {
            let rel = s.path.strip_prefix(&self.dir).unwrap_or(&s.path);
            let parts: Vec<String> = rel
                .parent()
                .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            let mut d = &mut root;
            for p in parts {
                d = d.dirs.entry(p).or_default();
            }
            d.files.push(i);
        }
        fn walk(
            d: &Dir,
            at: &std::path::Path,
            depth: usize,
            folded: &std::collections::BTreeSet<PathBuf>,
            scripts: &[Script],
            out: &mut Vec<TreeRow>,
        ) {
            for (name, sub) in &d.dirs {
                let path = at.join(name);
                let f = folded.contains(&path);
                out.push(TreeRow::Folder { path: path.clone(), name: name.clone(), depth, folded: f });
                if !f {
                    walk(sub, &path, depth + 1, folded, scripts, out);
                }
            }
            let mut files = d.files.clone();
            files.sort_by_key(|&i| scripts[i].name().to_lowercase());
            out.extend(files.into_iter().map(|index| TreeRow::File { index, depth }));
        }
        let mut out = Vec::new();
        walk(&root, &self.dir, 1, &self.folded, &self.scripts, &mut out);
        out
    }

    /// The scripts pane (Zed's project panel): the folder as a tree, folders fold, each file with
    /// its language's icon and what it is; it sits left or right of the editor and resizes.
    fn files_pane(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const INDENT: f32 = 14.;
        let root_name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.dir.display().to_string());
        let root_folded = self.folded.contains(&self.dir);
        let lang_color = |l: CodeLanguage| if l == CodeLanguage::Rust { theme::data(5) } else { theme::data(4) };
        let guide = |depth: usize| {
            h_flex().flex_none().h_full().children((1..depth).map(|_| {
                div().flex_none().w(px(INDENT)).h_full().border_l_1().border_color(color::border().opacity(0.6))
            }))
        };
        let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
        let dir = self.dir.clone();
        rows.push(
            h_flex()
                .id("code-tree-root")
                .h(px(24.))
                .px(px(theme::XS))
                .gap(px(theme::XS))
                .items_center()
                .rounded(px(theme::RADIUS_SM))
                .hover(|d| d.bg(color::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |w, _, _, cx| {
                    if !w.folded.remove(&dir) {
                        w.folded.insert(dir.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if root_folded { IconName::ChevronRight } else { IconName::ChevronDown })
                        .xsmall()
                        .text_color(color::text_muted()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text())
                        .child(root_name),
                )
                .into_any_element(),
        );
        if !root_folded {
            for row in self.tree_rows() {
                match row {
                    TreeRow::Folder { path, name, depth, folded } => {
                        let p = path.clone();
                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("code-tree-dir-{}", path.display())))
                                .h(px(24.))
                                .pr(px(theme::XS))
                                .items_center()
                                .rounded(px(theme::RADIUS_SM))
                                .hover(|d| d.bg(color::hover()))
                                .cursor_pointer()
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if !w.folded.remove(&p) {
                                        w.folded.insert(p.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(div().flex_none().w(px(theme::XS)))
                                .child(guide(depth))
                                .child(
                                    Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown })
                                        .xsmall()
                                        .text_color(color::text_muted()),
                                )
                                .child(
                                    Icon::new(if folded { IconName::Folder } else { IconName::FolderOpen })
                                        .small()
                                        .text_color(color::text_muted()),
                                )
                                .child(
                                    div()
                                        .ml(px(theme::XS))
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(color::text())
                                        .child(name),
                                )
                                .into_any_element(),
                        );
                    }
                    TreeRow::File { index, depth } => {
                        let s = &self.scripts[index];
                        let kind = match (&s.meta.command, &s.meta.node) {
                            (Some(_), Some(_)) => "command · node",
                            (Some(_), None) => "command",
                            (None, Some(_)) => "node",
                            (None, None) => "",
                        };
                        let selected = self.selected == Some(index);
                        let file = s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        // Zed's colours: unsaved here, changed since the commit, new
                        let unsaved = selected && self.dirty;
                        let mark = self.git.get(&s.path).copied();
                        let name_color = match mark {
                            Some(GitMark::Modified) => color::warning(),
                            Some(GitMark::New) => color::success(),
                            None => color::text(),
                        };
                        let badge = mark.map(|m| match m {
                            GitMark::Modified => ("M", color::warning()),
                            GitMark::New => ("U", color::success()),
                        });
                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("script-{}", s.name())))
                                .h(px(24.))
                                .pr(px(theme::SM))
                                .items_center()
                                .rounded(px(theme::RADIUS_SM))
                                .when(selected, |d| {
                                    d.bg(color::selection()).border_l_2().border_color(color::selection_edge())
                                })
                                .when(!selected, |d| d.hover(|d| d.bg(color::hover())))
                                .cursor_pointer()
                                .on_click(cx.listener(move |w, _, window, cx| w.select(index, window, cx)))
                                .child(div().flex_none().w(px(theme::XS)))
                                .child(guide(depth))
                                .child(div().flex_none().w(px(16.)))
                                .child(
                                    Icon::new(if s.language == CodeLanguage::Rust {
                                        IconName::FileCode
                                    } else {
                                        IconName::FileText
                                    })
                                    .small()
                                    .text_color(lang_color(s.language)),
                                )
                                .child(
                                    div()
                                        .ml(px(theme::XS))
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(name_color)
                                        .child(file),
                                )
                                .when(!kind.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .max_w(px(96.))
                                            .truncate()
                                            .text_xs()
                                            .text_color(color::text_muted())
                                            .child(kind),
                                    )
                                })
                                .when(unsaved, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .ml(px(theme::XS))
                                            .size(px(7.))
                                            .rounded_full()
                                            .bg(color::accent_mark()),
                                    )
                                })
                                .children(badge.map(|(l, c)| {
                                    div()
                                        .flex_none()
                                        .ml(px(theme::XS))
                                        .w(px(12.))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c)
                                        .child(l)
                                }))
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        if self.scripts.is_empty() {
            rows.push(
                div()
                    .px(px(theme::SM))
                    .py(px(theme::SM))
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("No scripts yet: New .py or New .rs.")
                    .into_any_element(),
            );
        }
        let left = self.files_left;
        let edge = div()
            .absolute()
            .top_0()
            .bottom_0()
            .when(left, |d| d.right(px(-3.)))
            .when(!left, |d| d.left(px(-3.)))
            .w(px(6.))
            .cursor_col_resize()
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|w, e: &gpui_kit::MouseDownEvent, _, cx| {
                    w.files_drag = Some((e.position.x.as_f32(), w.files_w));
                    cx.stop_propagation();
                }),
            );
        let me = cx.entity().downgrade();
        v_flex()
            .id("code-scripts-pane")
            .relative()
            .flex_none()
            .w(px(self.files_w))
            // Right-click: where the pane sits, and the rest of its actions
            .context_menu(move |m: PopupMenu, _, _| {
                let (a, b, c) = (me.clone(), me.clone(), me.clone());
                m.item(PopupMenuItem::new(if left { "Move to the right" } else { "Move to the left" }).on_click(
                    move |_, _, cx| {
                        let _ = a.update(cx, |w, cx| {
                            w.files_left = !w.files_left;
                            cx.notify();
                        });
                    },
                ))
                .item(PopupMenuItem::new("Look for scripts again").on_click(move |_, _, cx| {
                    let _ = b.update(cx, |w, cx| w.rescan(cx));
                }))
                .separator()
                .item(PopupMenuItem::new("Hide the scripts").on_click(move |_, _, cx| {
                    let _ = c.update(cx, |w, cx| {
                        w.sidebar_open = false;
                        cx.notify();
                    });
                }))
            })
            .h_full()
            .rounded(px(theme::RADIUS_LG))
            .bg(color::panel())
            .child(
                h_flex()
                    .flex_none()
                    .h(px(34.))
                    .pl(px(theme::MD))
                    .pr(px(theme::XS))
                    .gap(px(2.))
                    .items_center()
                    .border_b_1()
                    .border_color(color::border())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color::text_muted())
                            .child(format!("SCRIPTS  {}", self.scripts.len())),
                    )
                    .child(
                        Button::new("code-scripts-refresh")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RotateCcw)
                            .tooltip("Look for scripts again")
                            .on_click(cx.listener(|w, _, _, cx| w.rescan(cx))),
                    ),
            )
            .child(
                v_flex()
                    .id("code-scripts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(theme::XS))
                    .gap(px(1.))
                    .children(rows),
            )
            .child(edge)
    }
}

impl CodeWorkspace {
    /// The change marks' toggle, and while on, what they compare against with the count.
    fn changes_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.show_changes;
        let has_commit = self.tracking.as_ref().is_some_and(|t| t.has_commit());
        h_flex()
            .gap(px(theme::XS))
            .items_center()
            .child(
                Button::new("code-changes")
                    .small()
                    .ghost()
                    .icon(IconName::GitCompare)
                    .label(self.changes_text.clone().unwrap_or_else(|| "Changes".into()))
                    .selected(on)
                    .tooltip(with_key("Mark changed lines, git style", "toggle_changes"))
                    .on_click(cx.listener(|w, _, _, cx| w.toggle_changes(cx))),
            )
            .when(on, |row| {
                row.children(ChangeBase::ALL.into_iter().map(|base| {
                    let unavailable = base == ChangeBase::Commit && !has_commit;
                    Button::new(SharedString::from(format!("code-changes-{base:?}")))
                        .xsmall()
                        .ghost()
                        .label(base.title())
                        .selected(self.change_base == base)
                        .disabled(unavailable)
                        .tooltip(if unavailable { "Not in a git repository with a commit" } else { base.title() })
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Err(e) = w.set_change_base(base, cx) {
                                w.message = Some((true, e));
                            }
                        }))
                }))
            })
    }
}

fn ports(p: &[Port]) -> String {
    if p.is_empty() {
        "nothing".into()
    } else {
        p.iter().map(|p| format!("{}:{}", p.name, p.ty)).collect::<Vec<_>>().join(", ")
    }
}
