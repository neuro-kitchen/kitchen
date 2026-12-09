//! The Code workspace: one space to write the app's custom commands and pipeline steps, in
//! Python or Rust. Scripts tree on the left, the editor (kitchen-ui's `CodeView`: highlighting,
//! errors on their lines) in the middle, the run panel (output, the result, errors) under it.
//!
//! A script runs against what is in front of the user ([`crate::run`]); its header says what it is
//! ([`crate::header`]). With `command`, the script becomes a command ([`CodeWorkspace::register`]);
//! with `node`, a pipeline step ([`CodeWorkspace::nodes`]) whose port types are the app's
//! ([`CodeWorkspace::new`] takes them). Running a script is a job with a cancel button; what it
//! ran is reported ([`CodeEvent::Finished`]) for the app to record in its session.

use std::collections::HashMap;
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
use gpui_kit::AnyElement;

mod actions;
mod arrange;
mod cells_run;
mod documents;
mod edit_ops;
mod files;
mod folders;
mod goto;
mod layout;
mod output;
mod outside;
mod servers;
mod tabs;
mod view;
mod view_items;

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
    /// The open script's cells (none: a plain script), and the ▶ clicks of its editor.
    cells: Vec<crate::cells::Cell>,
    cell_runs: Option<Subscription>,
    /// The open editor's caret: the status bar follows it.
    caret_watch: Option<Subscription>,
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
    /// The scripts open as tabs, in order (each until it is closed).
    open: Vec<PathBuf>,
    /// The editors of open tabs not selected now: their edits and undo kept, and whether they
    /// differ from their files.
    buffers: HashMap<PathBuf, (Entity<CodeView>, Subscription, bool)>,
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
    /// The workspace's dock (built at the first frame): Scripts, the editor, the pinned group.
    layout: Option<layout::Layout>,
    /// A part to bring to the front at the next frame (a run shows Output).
    reveal: Option<layout::Part>,
    /// Folders folded in the scripts list.
    folded: std::collections::BTreeSet<PathBuf>,
    /// The folders under the scripts folder (an empty one shows too).
    folders: Vec<PathBuf>,
    /// A name being typed in the tree (new folder or script, rename).
    /// The go bar over the editor (Ctrl+G, Ctrl+Shift+O, Shift+F12, F2).
    goto: Option<goto::GoTo>,
    /// Long lines wrap (Alt+Z).
    wrap: bool,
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
            cells: Vec::new(),
            cell_runs: None,
            caret_watch: None,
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
            open: Vec::new(),
            buffers: HashMap::new(),
            formatted: None,
            shown_formatted: None,
            tool_problems: Vec::new(),
            // One server per tool and folder for the whole process (code areas share them)
            servers: crate::inline_lsp::shared_servers(),
            attached: Vec::new(),
            missing_servers: Vec::new(),
            _watch: None,
            vocabulary: Rc::new(Vocabulary::python()),
            layout: None,
            reveal: None,
            folded: Default::default(),
            folders: Vec::new(),
            goto: None,
            wrap: false,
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

    /// Puts `console` in the pinned group, with Variables beside it.
    pub fn set_console(&mut self, console: Entity<crate::console::ConsoleView>) {
        self.repl = Some(console);
    }

    /// The Console in the pinned group, when the app gave one.
    pub fn console(&self) -> Option<Entity<crate::console::ConsoleView>> {
        self.repl.clone()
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
    /// The open script differs from its file.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The go bar is open (Go to Line, Go to Symbol, references, rename).
    pub fn go_bar_open(&self) -> bool {
        self.goto.is_some()
    }

    /// The scripts open as tabs, in order.
    pub fn open_tabs(&self) -> &[PathBuf] {
        &self.open
    }

    pub fn editor(&self) -> Option<Entity<CodeView>> {
        self.editor.as_ref().map(|(e, _)| e.clone())
    }

    /// What a script in `language` completes: Python's names and the app's for Python; for
    /// another language only the script's own (its server adds the rest).
    pub(super) fn words_for(&self, language: CodeLanguage) -> Rc<Vocabulary> {
        match language {
            CodeLanguage::Python => self.vocabulary.clone(),
            _ => Rc::new(Vocabulary::default()),
        }
    }

    /// Completes `vocabulary`'s names (the app's API and the libraries its scripts use) besides
    /// Python's and the script's own; scripts opened from now on get it.
    pub fn set_vocabulary(&mut self, vocabulary: Vocabulary) {
        self.vocabulary = Rc::new(Vocabulary::python().with(vocabulary));
    }

    /// Uses `command` (`code -g {file}:{line}`) as the external editor for this workspace; none:
    /// the user's choice (Programs › Language servers › Editor), else one found
    /// (`external::resolve`).
    pub fn set_external_editor(&mut self, command: Option<String>) {
        self.external_setting = command.filter(|c| !c.trim().is_empty());
    }

    /// The editor "Open in editor" starts.
    pub fn external_editor(&self) -> ExternalEditor {
        let chosen = self.external_setting.clone().or_else(crate::editor_choice::current);
        external::resolve(chosen.as_deref())
    }
}

fn id_of(s: &Script) -> String {
    s.command_id().unwrap_or_else(|| s.name())
}
