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
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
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

mod dock;
mod documents;
mod files;
mod folders;
mod view;

use files::git_marks;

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
    /// The app's view-only documents, and which is open in place of the script.
    documents: Vec<documents::Document>,
    document: Option<usize>,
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
    /// A new script and its template: removed when another is opened while it is still the
    /// template (a script nobody wrote in is not kept).
    untouched: Option<(PathBuf, String)>,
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
    /// The open script's language servers that are on but not installed (Code says so).
    missing_servers: Vec<&'static str>,
    _watch: Option<Task<()>>,
    /// What the editor completes: the app's names and Python's.
    vocabulary: Rc<Vocabulary>,
    /// The dock under the editor: Output and the Console.
    dock: dock::Dock,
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
    /// The folders under the scripts folder (an empty one shows too).
    folders: Vec<PathBuf>,
    /// A name being typed in the tree (new folder or script, rename).
    name_edit: Option<(folders::NameEdit, Entity<gpui_kit::component::input::InputState>, Subscription)>,
    /// The Console in the dock, when the app has one.
    repl: Option<Entity<crate::console::ConsoleView>>,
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
        // What `import lucem` and the tables are, for the language servers
        #[cfg(not(target_arch = "wasm32"))]
        if watch && let Some(o) = &ops {
            crate::stubs::write(&dir, &o.aliases);
        }
        let mut ws = Self {
            dir,
            store,
            ops,
            port_types,
            runner: default_runner(),
            async_runner: None,
            context: Rc::new(context),
            scripts: Vec::new(),
            documents: Vec::new(),
            document: None,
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
            untouched: None,
            formatted: None,
            shown_formatted: None,
            tool_problems: Vec::new(),
            // One server per tool and folder for the whole process (code areas share them)
            servers: crate::inline_lsp::shared_servers(),
            attached: Vec::new(),
            missing_servers: Vec::new(),
            _watch: None,
            vocabulary: Rc::new(Vocabulary::python()),
            dock: Default::default(),
            sidebar_open: true,
            files_left: true,
            files_w: 248.,
            files_drag: None,
            folded: Default::default(),
            folders: Vec::new(),
            name_edit: None,
            repl: None,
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

    /// Puts `console` in the dock under the editor (its tab beside Output).
    pub fn set_console(&mut self, console: Entity<crate::console::ConsoleView>) {
        self.repl = Some(console);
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
            let (editor, vocabulary) = (editor.downgrade(), self.vocabulary.clone());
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
                        if tell.send_blocking(()).is_err() {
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
        self.not_a_document("open a script first")?;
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
        self.not_a_document("nothing to save")?;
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
    fn drop_untouched(&mut self, next: &Path, cx: &mut Context<Self>) -> bool {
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

    /// Runs the selected script (saved first) with `args`, off the UI thread, as a job.
    pub fn run_selected(&mut self, args: Value, cx: &mut Context<Self>) -> Result<(), String> {
        self.not_a_document("open a script to run it")?;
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
        self.show_dock(dock::DockTab::Output);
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
