//! The app's part ([`PipelineHost`]) and the document every view of the pipeline edits
//! ([`PipelineDoc`]): the graph, its undo history, what the last run said of each node.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyView, App, Context, Entity, EventEmitter, Hsla, RenderImage, SharedString, WeakEntity, Window};
use kitchen_contract::{Catalog, ParamSpec, ParamValue, Pipeline, Problem, Type};

use crate::graph::{Graph, ItemId};

/// A source the app can add to the pipeline (an image's channel, a recording, the open table).
#[derive(Clone, Debug, PartialEq)]
pub struct SourceOption {
    /// The source's name in the pipeline (`table`, `dapi`).
    pub name: String,
    /// What the menu says ("Open table: Fisher's Iris").
    pub title: SharedString,
    /// What it carries.
    pub ty: Type,
}

/// What the last run said of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeState {
    /// Waiting for a worker.
    Queued,
    /// Running, with its progress (0–1) when known.
    Running(Option<f32>),
    /// Done in `ms`.
    Done {
        /// How long it took.
        ms: f64,
    },
    /// Taken from an earlier identical run.
    Reused,
    /// Failed, and why.
    Failed(String),
    /// Running live, with its figure ("0.9 ms per block · 2.4 k events/s"): a device's chain.
    Live(String),
    /// Refused by what runs it, and why (a step a device cannot run): drawn dashed.
    Refused(String),
}

impl NodeState {
    /// Its word on the card.
    pub fn word(&self) -> String {
        match self {
            NodeState::Queued => "queued".into(),
            NodeState::Running(Some(p)) => format!("{:.0}%", p * 100.),
            NodeState::Running(None) => "running".into(),
            NodeState::Done { ms } if *ms >= 1000. => format!("{:.1} s", ms / 1000.),
            NodeState::Done { ms } => format!("{ms:.0} ms"),
            NodeState::Reused => "reused".into(),
            NodeState::Failed(_) => "failed".into(),
            NodeState::Live(figure) => figure.clone(),
            NodeState::Refused(_) => "refused".into(),
        }
    }
}

/// What a node's card shows under its title: its result.
#[derive(Clone)]
pub enum NodePreview {
    /// An image (a mask, a plot, a trace).
    Image(Arc<RenderImage>),
    /// A line of text ("150 rows · 5 columns", "F(2, 147) = 119.3, p < 0.0001").
    Text(SharedString),
}

/// How node cards look ([`PipelineHost::card_style`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardStyle {
    /// The title and one line (the result, or the op's ports): garnish's.
    Compact,
    /// The title and a preview image under it: lucem's.
    Preview,
    /// The title and the op's parameters as rows, numbers dragged to step them: dsp-kitchen's.
    Params,
}

/// Where a recipe comes from ([`RecipeEntry::origin`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RecipeOrigin {
    /// Made in this project (the session's).
    Session,
    /// Shipped with the app.
    BuiltIn,
    /// The person's own library (kept across projects).
    Library,
}

impl RecipeOrigin {
    /// Its heading in the Recipes pane.
    pub fn title(self) -> &'static str {
        match self {
            RecipeOrigin::Session => "This project",
            RecipeOrigin::BuiltIn => "Built in",
            RecipeOrigin::Library => "Your library",
        }
    }
}

/// A recipe the Recipes pane offers: a saved chain, applied as one operation of the catalog
/// (a contract `OpSource::Recipe` op).
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeEntry {
    /// The operation it is in the catalog (`recipe:spikes`): Apply adds it, and the pane lists
    /// the nodes that use it.
    pub op: String,
    /// Its name.
    pub title: SharedString,
    /// One line: what it does ("band-pass 300–6000 Hz, CAR, whiten").
    pub summary: SharedString,
    /// Where it comes from.
    pub origin: RecipeOrigin,
    /// Its version (`v1`), shown beside where it comes from; 0 when it has none.
    pub version: u32,
    /// Its labels (`filter`, `ephys`), shown as chips.
    pub labels: Vec<SharedString>,
}

impl RecipeEntry {
    /// A recipe with no version and no labels.
    pub fn new(
        op: impl Into<String>,
        title: impl Into<SharedString>,
        summary: impl Into<SharedString>,
        origin: RecipeOrigin,
    ) -> Self {
        Self { op: op.into(), title: title.into(), summary: summary.into(), origin, version: 0, labels: Vec::new() }
    }

    /// With its version.
    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// With its labels.
    pub fn labels(mut self, labels: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.labels = labels.into_iter().map(Into::into).collect();
        self
    }
}

/// A named set of parameter values for one operation ("Spikes", "LFP"), offered in the inspector
/// ([`PipelineHost::presets`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    /// Its name.
    pub name: SharedString,
    /// The values it sets; parameters it does not name keep theirs.
    pub params: BTreeMap<String, ParamValue>,
}

/// Where an operation is explained and written ([`PipelineHost::op_help`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpHelp {
    /// What it does, in Markdown (the inspector shows it under the parameters).
    pub explainer: Option<String>,
    /// Links: its documentation, its source, its GPU kernel (words, URL).
    pub links: Vec<OpLink>,
}

/// One link of an operation's help.
#[derive(Clone, Debug, PartialEq)]
pub struct OpLink {
    /// What it points to ("Docs", "Source", "GPU kernel").
    pub label: SharedString,
    /// Its icon.
    pub icon: IconName,
    /// Where.
    pub url: String,
}

impl OpLink {
    /// The operation's documentation.
    pub fn docs(url: impl Into<String>) -> Self {
        Self { label: "Docs".into(), icon: IconName::BookOpen, url: url.into() }
    }

    /// The code that runs it.
    pub fn source(url: impl Into<String>) -> Self {
        Self { label: "Source".into(), icon: IconName::FileCode, url: url.into() }
    }

    /// The GPU kernel it launches.
    pub fn kernel(url: impl Into<String>) -> Self {
        Self { label: "GPU kernel".into(), icon: IconName::Cpu, url: url.into() }
    }
}

/// What an output of the pipeline is ([`PipelineHost::output_kind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// Kept: a result in the store, or a file written.
    Written,
    /// Shown in one of the app's views (dsp-kitchen's `view:<id>`), not written.
    Shown,
}

impl OutputKind {
    /// Its icon on the card.
    pub fn icon(self) -> IconName {
        match self {
            OutputKind::Written => IconName::LogOut,
            OutputKind::Shown => IconName::Eye,
        }
    }

    /// Its word on the card ("output", "view").
    pub fn word(self) -> &'static str {
        match self {
            OutputKind::Written => "output",
            OutputKind::Shown => "view",
        }
    }
}

/// A button the app adds to the canvas' tool bar ([`PipelineHost::actions`]): "Send to
/// devices".
#[derive(Clone, Debug, PartialEq)]
pub struct HostAction {
    /// What [`PipelineHost::act`] gets.
    pub id: SharedString,
    /// Its label.
    pub label: SharedString,
    /// Its icon.
    pub icon: IconName,
    /// Its tooltip (why it is greyed, when it is).
    pub tip: SharedString,
    /// Whether it can be clicked.
    pub enabled: bool,
}

/// What an app gives the Pipeline workspace: its operations, the sources it offers, how a run is
/// made, and the colours of its types. Everything else (the canvas, the inspector, the toolbar,
/// undo) is kitchen's.
pub trait PipelineHost: 'static {
    /// The app's operations (their ports and parameters draw the nodes and the inspector).
    fn catalog(&self, cx: &App) -> Arc<Catalog>;

    /// The sources a person can add now.
    fn sources(&self, _cx: &App) -> Vec<SourceOption> {
        Vec::new()
    }

    /// One line on what source `name` holds now ("Fisher's Iris · 150 rows").
    fn describe_source(&self, _name: &str, _ty: &Type, _cx: &App) -> Option<SharedString> {
        None
    }

    /// The app's name, on the canvas's title ("garnish pipeline").
    fn name(&self) -> SharedString {
        "Pipeline".into()
    }

    /// Whether node cards hold a preview (an image under the title, lucem's); otherwise they are
    /// compact, their result one line under the title (garnish's). [`Self::card_style`] decides,
    /// and by default follows this.
    fn previews(&self) -> bool {
        false
    }

    /// How node cards look (default: [`CardStyle::Preview`] when [`Self::previews`], else
    /// [`CardStyle::Compact`]).
    fn card_style(&self) -> CardStyle {
        if self.previews() { CardStyle::Preview } else { CardStyle::Compact }
    }

    /// Whether the person asked for less motion: no data flowing along the edges into a running
    /// node.
    fn reduced_motion(&self, _cx: &App) -> bool {
        false
    }

    /// The recipes the Recipes pane offers (the session's, built in, the person's library). None:
    /// the pane says how to make one.
    fn recipes(&self, _cx: &App) -> Vec<RecipeEntry> {
        Vec::new()
    }

    /// Where the person's library of recipes is kept (`~/.local/share/app/recipes`), shown under
    /// the Recipes pane. None: not shown.
    fn recipes_place(&self, _cx: &App) -> Option<SharedString> {
        None
    }

    /// Named parameter sets of operation `op`, offered in the inspector.
    fn presets(&self, _op: &str, _cx: &App) -> Vec<Preset> {
        Vec::new()
    }

    /// The app's own editor of parameter `param` of node `node` (a channel map's table), drawn in
    /// the inspector in place of the field. The host keeps the view (one per node and parameter)
    /// and edits the node through `doc`. `None`: the inspector's own field.
    fn param_editor(
        &self,
        _node: &str,
        _param: &ParamSpec,
        _doc: &Entity<PipelineDoc>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyView> {
        None
    }

    /// Whether parameter `param` of operation `op` has no row in the inspector (the app edits it in
    /// its own section, [`Self::node_editor`]).
    fn hides_param(&self, _op: &str, _param: &str) -> bool {
        false
    }

    /// Where operation `op` is explained and written: its Markdown explainer and its links.
    fn op_help(&self, _op: &str) -> Option<OpHelp> {
        None
    }

    /// What output `name` is (default: [`OutputKind::Shown`] for a name `view:<id>`, else
    /// [`OutputKind::Written`]).
    fn output_kind(&self, name: &str) -> OutputKind {
        if name.starts_with("view:") { OutputKind::Shown } else { OutputKind::Written }
    }

    /// A type's colour: its ports and edges (default: a data colour picked by its name).
    fn type_color(&self, ty: &Type) -> Hsla {
        let h = ty.0.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
        kitchen_ui::theme::data(h as usize % 6)
    }

    /// An operation family's icon.
    fn family_icon(&self, _family: &str) -> IconName {
        IconName::Workflow
    }

    /// Operations offered as one-click buttons in the inspector, by id.
    fn quick_ops(&self, _cx: &App) -> Vec<String> {
        Vec::new()
    }

    /// The run button's words ("Run", "Run on view").
    fn run_label(&self) -> SharedString {
        "Run".into()
    }

    /// Runs the pipeline; reports each node's state and preview back into `doc`
    /// ([`PipelineDoc::set_state`], [`PipelineDoc::set_preview`]).
    fn run(&self, pipeline: Pipeline, doc: WeakEntity<PipelineDoc>, window: &mut Window, cx: &mut App);

    /// Whether "Make recipe" is offered.
    fn makes_recipes(&self) -> bool {
        false
    }

    /// Saves the pipeline as a recipe.
    fn make_recipe(&self, _pipeline: &Pipeline, _window: &mut Window, _cx: &mut App) {}

    /// A double-click on an item (show a source or a result in the app's view).
    fn open(&self, _item: &ItemId, _window: &mut Window, _cx: &mut App) {}

    /// The pipeline changed (keep it in the project, a file).
    fn changed(&self, _pipeline: &Pipeline, _cx: &mut App) {}

    /// Whether the app keeps the undo history (its own document is the truth, and [`Self::changed`]
    /// turns each edit into one of its steps). Then the canvas's undo and redo call [`Self::undo`]
    /// and [`Self::redo`], and the app hands the result back with [`PipelineDoc::replace`]; the
    /// document keeps no history of its own.
    fn owns_history(&self) -> bool {
        false
    }

    /// Back one step in the app's history (with [`Self::owns_history`]).
    fn undo(&self, _cx: &mut App) {}

    /// Forward one step in the app's history (with [`Self::owns_history`]).
    fn redo(&self, _cx: &mut App) {}

    /// One line under a node's title in place of its ports: how the app would call the operation
    /// (`.bandpass(300, 6000)`). `None`: the ports.
    fn call_line(&self, _op: &str, _params: &BTreeMap<String, ParamValue>) -> Option<SharedString> {
        None
    }

    /// The app's own part of source `name` in the inspector, under its name and type (the part
    /// of the recording a run reads…). The host keeps the view. `None`: nothing.
    fn source_editor(&self, _name: &str, _window: &mut Window, _cx: &mut App) -> Option<AnyView> {
        None
    }

    /// The app's buttons in the tool bar, after Run and Make recipe ("Send to devices").
    fn actions(&self, _cx: &App) -> Vec<HostAction> {
        Vec::new()
    }

    /// One of [`PipelineHost::actions`] clicked, with the pipeline as it is.
    fn act(&self, _id: &str, _pipeline: &Pipeline, _window: &mut Window, _cx: &mut App) {}

    /// A note after the pipeline's state in the strip over the canvas ("2 changes not sent"),
    /// and whether it wants attention.
    fn note(&self, _cx: &App) -> Option<(SharedString, bool)> {
        None
    }

    /// Lines the app adds to the run panel (what its devices say), newest last.
    fn log(&self, _cx: &App) -> Vec<SharedString> {
        Vec::new()
    }

    /// The app's own section of node `id` in the inspector, under its parameters (a recipe use's
    /// definition: its name, labels, operations). The host keeps the view. `None`: nothing.
    fn node_editor(
        &self,
        _id: &str,
        _doc: &Entity<PipelineDoc>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyView> {
        None
    }
}

/// What the document tells its views.
#[derive(Clone, Debug, PartialEq)]
pub enum DocEvent {
    /// The graph changed.
    Changed,
    /// A run's states or previews changed.
    Results,
}

/// The pipeline being edited, shared by the canvas, the inspector and the app.
pub struct PipelineDoc {
    host: Rc<dyn PipelineHost>,
    graph: Graph,
    catalog: Arc<Catalog>,
    undo: Vec<Pipeline>,
    redo: Vec<Pipeline>,
    states: HashMap<String, NodeState>,
    previews: HashMap<String, NodePreview>,
    status: Option<SharedString>,
}

impl EventEmitter<DocEvent> for PipelineDoc {}

/// Undo steps kept.
const HISTORY: usize = 200;

impl PipelineDoc {
    /// The document of `pipeline`, for `host`.
    pub fn new(host: Rc<dyn PipelineHost>, pipeline: Pipeline, cx: &mut Context<Self>) -> Self {
        let catalog = host.catalog(cx);
        Self {
            host,
            graph: Graph::new(pipeline),
            catalog,
            undo: Vec::new(),
            redo: Vec::new(),
            states: HashMap::new(),
            previews: HashMap::new(),
            status: None,
        }
    }

    /// The app's part.
    pub fn host(&self) -> &Rc<dyn PipelineHost> {
        &self.host
    }

    /// The graph.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The pipeline file.
    pub fn pipeline(&self) -> &Pipeline {
        &self.graph.pipeline
    }

    /// The operations.
    pub fn catalog(&self) -> &Arc<Catalog> {
        &self.catalog
    }

    /// Reads the app's operations again (a script was added, a plugin installed).
    pub fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        self.catalog = self.host.catalog(cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
    }

    /// Replaces the pipeline (a file opened, a recipe applied); undo returns to the old one.
    pub fn replace(&mut self, pipeline: Pipeline, cx: &mut Context<Self>) {
        self.edit(cx, |g, _| {
            g.pipeline = pipeline;
            Ok(())
        });
    }

    /// Edits the graph; an error leaves it as it was and becomes the status line.
    pub fn edit<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Graph, &Catalog) -> Result<R, String>,
    ) -> Option<R> {
        let before = self.graph.pipeline.clone();
        match f(&mut self.graph, &self.catalog) {
            Ok(r) => {
                if self.graph.pipeline != before {
                    if !self.host.owns_history() {
                        self.undo.push(before);
                        if self.undo.len() > HISTORY {
                            self.undo.remove(0);
                        }
                        self.redo.clear();
                    }
                    self.status = None;
                    self.host.changed(&self.graph.pipeline, cx);
                    cx.emit(DocEvent::Changed);
                }
                cx.notify();
                Some(r)
            }
            Err(why) => {
                self.graph.pipeline = before;
                self.status = Some(why.into());
                cx.notify();
                None
            }
        }
    }

    /// Back one edit.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> bool {
        if self.host.owns_history() {
            let host = self.host.clone();
            cx.defer(move |cx| host.undo(cx));
            return true;
        }
        let Some(p) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.graph.pipeline, p));
        self.host.changed(&self.graph.pipeline, cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
        true
    }

    /// Forward one edit.
    pub fn redo(&mut self, cx: &mut Context<Self>) -> bool {
        if self.host.owns_history() {
            let host = self.host.clone();
            cx.defer(move |cx| host.redo(cx));
            return true;
        }
        let Some(p) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.graph.pipeline, p));
        self.host.changed(&self.graph.pipeline, cx);
        cx.emit(DocEvent::Changed);
        cx.notify();
        true
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.host.owns_history() || !self.undo.is_empty()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        self.host.owns_history() || !self.redo.is_empty()
    }

    /// What the graph lacks to run (every problem at once), none when it can run.
    pub fn problems(&self) -> Vec<Problem> {
        self.graph.pipeline.check(&self.catalog).err().unwrap_or_default()
    }

    /// The last refusal or note ("table does not fit an input that takes stats").
    pub fn status(&self) -> Option<&SharedString> {
        self.status.as_ref()
    }

    /// Sets the status line.
    pub fn set_status(&mut self, s: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(s.into());
        cx.notify();
    }

    /// What the host shows changed (its actions, note, log, a live figure): the views redraw.
    pub fn host_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Node `id`'s last run.
    pub fn state(&self, id: &str) -> Option<&NodeState> {
        self.states.get(id)
    }

    /// Sets node `id`'s state (the host, while it runs).
    pub fn set_state(&mut self, id: &str, state: NodeState, cx: &mut Context<Self>) {
        self.states.insert(id.to_string(), state);
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Node `id`'s preview.
    pub fn preview(&self, id: &str) -> Option<&NodePreview> {
        self.previews.get(id)
    }

    /// Sets node `id`'s preview (the host, after a run).
    pub fn set_preview(&mut self, id: &str, preview: NodePreview, cx: &mut Context<Self>) {
        self.previews.insert(id.to_string(), preview);
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Forgets every state and preview (before a new run).
    pub fn clear_results(&mut self, cx: &mut Context<Self>) {
        self.states.clear();
        self.previews.clear();
        cx.emit(DocEvent::Results);
        cx.notify();
    }

    /// Runs the pipeline through the host, when it can run.
    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let problems = self.problems();
        if let Some(p) = problems.first() {
            let more = if problems.len() > 1 { format!(" (and {} more)", problems.len() - 1) } else { String::new() };
            self.set_status(format!("Cannot run: {}{more}", p.message), cx);
            return;
        }
        self.clear_results(cx);
        for id in self.graph.pipeline.nodes.keys().cloned().collect::<Vec<_>>() {
            self.states.insert(id, NodeState::Queued);
        }
        self.status = Some("Running…".into());
        let (host, pipeline, me) = (self.host.clone(), self.graph.pipeline.clone(), cx.entity().downgrade());
        // Outside this update: the host reports into the document as it runs
        window.defer(cx, move |window, cx| host.run(pipeline, me, window, cx));
        cx.notify();
    }
}
